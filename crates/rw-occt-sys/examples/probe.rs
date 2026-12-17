//! A linked probe of the STEP kernel: calls each of the shim's six entry
//! points and prints what it measured. CI reads this binary's size and
//! library list (R9.9). Every line it prints starts with `probe:`, so
//! anything else on stdout or stderr came from the kernel (F12).
//!
//! The program it builds is `rw-solid`'s byte fixture
//! (`tests/brep/all_ops.brep`), which uses every record and segment kind;
//! it is included as bytes, so the probe links nothing of `rw-solid` and its
//! size difference is the kernel's.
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
    use rw_occt_sys::{Check, ErrorKind, Solid, StepHeader, VOLUME_EPS};

    /// `rw-solid`'s byte fixture: a program that uses every record and
    /// segment kind. `rw-solid`'s `brep_byte_fixture_is_pinned` rewrites it
    /// with the format, and this crate's `byte_fixture_builds_a_sound_solid`
    /// builds it, so the probe runs the bytes both sides are held to and
    /// cannot fall behind a format change.
    const PROGRAM: &[u8] = include_bytes!("../../rw-solid/tests/brep/all_ops.brep");

    fn expect(what: &str, ok: bool) -> Result<(), String> {
        if ok {
            Ok(())
        } else {
            Err(format!("{what}: unexpected result"))
        }
    }

    fn report(what: &str, solid: &Solid) -> Result<(Check, f64), String> {
        let check = solid.check().map_err(|e| e.to_string())?;
        let volume = solid.measure(VOLUME_EPS).map_err(|e| e.to_string())?.volume;
        println!(
            "probe: {what}: volume {volume:.4} mm^3, faces {}",
            check.surface_text()
        );
        expect(what, volume > 0.0)?;
        Ok((check, volume))
    }

    pub fn run() -> Result<(), String> {
        println!(
            "probe: STEP kernel linked: {}, {}",
            rw_occt_sys::LINKED,
            rw_occt_sys::kernel_version()
        );

        let program = PROGRAM.to_vec();
        let solid = Solid::build(&program).map_err(|e| e.to_string())?;
        let (check, volume) = report("every record and segment kind", &solid)?;
        check
            .require_sound(1, &[1])
            .map_err(|e| format!("the built solid: {e}"))?;

        let header = StepHeader {
            name: "probe",
            product: "probe",
            originating_system: "RocketWright probe",
            ..StepHeader::default()
        };
        let bytes = solid.write_step(&header).map_err(|e| e.to_string())?;
        let again = solid.write_step(&header).map_err(|e| e.to_string())?;
        expect("two writes agree", bytes == again)?;
        let back = Solid::read_step(&bytes).map_err(|e| e.to_string())?;
        let (back_check, back_volume) = report("read back", &back)?;
        // The same closed solid, but not the kernel's validity flag: the
        // fixture's plate cuts into the nose's cone and that join is
        // flagged after a STEP round trip. The product judges its own parts'
        // round trips (rw-project's step_dispatch, the sweep).
        expect(
            "read back closed, one solid, the same faces",
            back_check.closed
                && back_check.free_edges == 0
                && back_check.nonmanifold_edges == 0
                && back_check.solids == 1
                && back_check.surfaces == check.surfaces,
        )?;
        // The bound the product holds its own round trips to.
        let rel = ((back_volume - volume) / volume).abs();
        expect(
            &format!("read back volume ({rel:.1e} relative)"),
            rel <= 1e-6,
        )?;
        println!("probe: STEP file of {} bytes", bytes.len());
        if let Some(path) = std::env::args_os().nth(1) {
            std::fs::write(&path, &bytes).map_err(|e| format!("write: {e}"))?;
        }

        // Failures come back as values, and print nothing.
        let mut bad = program.clone();
        bad[0] = b'X';
        expect(
            "a program with the wrong magic",
            Solid::build(&bad).is_err_and(|e| e.kind == ErrorKind::Program),
        )?;
        expect(
            "a program cut short",
            Solid::build(&program[..program.len() - 3])
                .is_err_and(|e| e.kind == ErrorKind::Program),
        )?;
        expect(
            "bytes that are not STEP",
            Solid::read_step(b"not a STEP file").is_err_and(|e| e.kind == ErrorKind::Read),
        )?;
        for kind in 0..3 {
            expect(
                "an exception became an error",
                rw_occt_sys::test_throw(kind).is_err(),
            )?;
        }
        Ok(())
    }
}
