//! A linked probe of the STEP kernel: calls every entry point of the shim
//! once and prints what it measured. CI reads this binary's size and library
//! list (R9.9). Every line it prints starts with `probe:`, so anything else
//! on stdout or stderr came from the kernel (F12).
//!
//! Built without the `step` feature it links nothing and says so; the size
//! difference between the two builds is what the kernel adds.
//!
//!   cargo run --release -p rw-occt-sys --features step --example probe [out.step]
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

#[cfg(not(feature = "step"))]
fn main() {
    println!(
        "probe: STEP kernel linked: {} (build with --features step)",
        rw_occt_sys::LINKED
    );
}

#[cfg(feature = "step")]
fn main() -> std::process::ExitCode {
    match probe::run() {
        Ok(()) => {
            println!("probe: ok");
            std::process::ExitCode::SUCCESS
        }
        Err(e) => {
            println!("probe: FAILED: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(feature = "step")]
mod probe {
    use std::f64::consts::{PI, TAU};

    use rw_occt_sys::{Error, Op, Profile, Result, Shape, StepOptions, XY, XZ, Z_AXIS};

    fn check(what: &str, ok: bool) -> Result<()> {
        if ok {
            Ok(())
        } else {
            Err(Error(format!("{what}: unexpected result")))
        }
    }

    fn report(what: &str, shape: &Shape) -> Result<f64> {
        let census = shape.census()?;
        let volume = shape.props(1e-9)?.volume;
        println!(
            "probe: {what}: volume {volume:.4} mm^3, faces {}",
            census.surface_text()
        );
        check(
            what,
            census.valid && census.closed && census.solids == 1 && volume > 0.0,
        )?;
        Ok(volume)
    }

    pub fn run() -> Result<()> {
        println!(
            "probe: STEP kernel linked: {}, OpenCascade {}",
            rw_occt_sys::LINKED,
            rw_occt_sys::occt_version()
        );

        // Extrude, with a hole: a 40 x 20 x 5 plate with a bore of radius 4.
        let mut plate = Profile::new(&XY)?;
        plate.polygon(&[[-20., -10.], [20., -10.], [20., 10.], [-20., 10.]])?;
        plate.new_loop()?;
        plate.circle([0., 0.], 4.0)?;
        let plate = plate.extrude(5.0)?;
        let v = report("extrude", &plate)?;
        check("plate volume", (v - (800.0 - PI * 16.0) * 5.0).abs() < 1e-6)?;

        // Revolve a quarter disc drawn with a line, an arc and a line: a
        // hemisphere of radius 10.
        let mut half = Profile::new(&XZ)?;
        let d = 10.0 * std::f64::consts::FRAC_1_SQRT_2;
        half.arc([0., 10.], [d, d], [10., 0.])?;
        half.line([10., 0.], [0., 0.])?;
        half.line([0., 0.], [0., 10.])?;
        let dome = half.revolve(&Z_AXIS, TAU)?;
        let v = report("revolve", &dome)?;
        check("dome volume", (v - TAU / 3.0 * 1000.0).abs() < 1e-5)?;

        // Loft between a spline section and a Bezier section.
        let lens = |y: f64, half_width: f64| -> Result<Profile> {
            let mut p = Profile::new(&[0., y, 0., 1., 0., 0., 0., 0., 1.])?;
            let n = 16;
            let pts: Vec<[f64; 2]> = (0..=n)
                .map(|i| {
                    let x = -half_width + 2.0 * half_width * f64::from(i) / f64::from(n);
                    [x, 2.0 * (1.0 - (x / half_width).powi(2))]
                })
                .collect();
            let params: Vec<f64> = (0..=n).map(f64::from).collect();
            p.spline(&pts, Some(&params))?;
            p.bezier(&[[half_width, 0.], [0., -3.], [-half_width, 0.]])?;
            Ok(p)
        };
        let (root, tip) = (lens(0.0, 12.0)?, lens(30.0, 6.0)?);
        let blade = Shape::loft(&[&root, &tip], true)?;
        report("loft", &blade)?;

        // Transform and the three booleans.
        let post = {
            let mut p = Profile::new(&XY)?;
            p.circle([0., 0.], 3.0)?;
            p.extrude(20.0)?
        };
        let post = post.translate([10., 0., -5.])?.rotate_z(PI / 6.0)?;
        let v_union = report("union", &plate.boolean(Op::Union, &[&post])?)?;
        let v_cut = report("difference", &plate.boolean(Op::Difference, &[&post])?)?;
        let v_common = report("intersection", &plate.boolean(Op::Intersection, &[&post])?)?;
        let v_plate = plate.props(1e-9)?.volume;
        let v_post = post.props(1e-9)?.volume;
        check(
            "union",
            (v_union - (v_plate + v_post - v_common)).abs() < 1e-6,
        )?;
        check("difference", (v_cut - (v_plate - v_common)).abs() < 1e-6)?;

        // Write, read back, and write again.
        let options = StepOptions {
            name: "probe",
            product_name: "probe",
            ..StepOptions::default()
        };
        let bytes = dome.write_step(&options)?;
        check("two writes agree", bytes == dome.write_step(&options)?)?;
        let back = Shape::read_step(&bytes)?;
        let v_back = report("read back", &back)?;
        check(
            "read back volume",
            (v_back - TAU / 3.0 * 1000.0).abs() < 1e-5,
        )?;
        println!("probe: STEP file of {} bytes", bytes.len());
        if let Some(path) = std::env::args_os().nth(1) {
            std::fs::write(&path, &bytes).map_err(|e| Error(format!("write: {e}")))?;
        }

        // The exception fence.
        for kind in 0..3 {
            check(
                "an exception became an error",
                rw_occt_sys::test_throw(kind).is_err(),
            )?;
        }
        Ok(())
    }
}
