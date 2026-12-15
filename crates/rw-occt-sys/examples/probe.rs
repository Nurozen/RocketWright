//! A linked probe of the STEP kernel: calls each of the shim's six entry
//! points and prints what it measured. CI reads this binary's size and
//! library list (R9.9). Every line it prints starts with `probe:`, so
//! anything else on stdout or stderr came from the kernel (F12).
//!
//! The program it builds is `rw-solid`'s byte fixture, which uses every
//! record and segment kind; it is read as bytes, so the probe links nothing
//! of `rw-solid` and its size difference is the kernel's.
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
    use std::f64::consts::PI;

    use rw_occt_sys::{ErrorKind, Solid, StepHeader, VOLUME_EPS};

    /// Just enough of `rw_solid::brep`'s byte format to write one program
    /// that uses every record and segment kind.
    #[derive(Default)]
    struct Program {
        records: Vec<(u32, Vec<u8>)>,
    }

    type M = [[f64; 4]; 3];
    const ID: M = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]];

    fn f(out: &mut Vec<u8>, values: &[f64]) {
        for v in values {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    fn u(out: &mut Vec<u8>, v: u32) {
        out.extend_from_slice(&v.to_le_bytes());
    }
    fn mat(out: &mut Vec<u8>, m: &M) {
        for row in m {
            f(out, row);
        }
    }

    enum Seg {
        Line([f64; 2]),
        /// to, centre, mid, radius, flags (1 ccw, 2 reversed).
        Arc([f64; 2], [f64; 2], [f64; 2], f64, u32),
        /// fit, params, check, tol.
        Spline(Vec<[f64; 2]>, Vec<f64>, Vec<[f64; 2]>, f64),
    }

    impl Program {
        fn op(&mut self, code: u32, payload: Vec<u8>) -> &mut Self {
            self.records.push((code, payload));
            self
        }
        fn mark(&mut self, node: &str) -> &mut Self {
            let mut p = Vec::new();
            u(&mut p, node.len() as u32);
            p.extend_from_slice(node.as_bytes());
            u(&mut p, 0);
            self.op(1, p)
        }
        fn wire(&mut self, frame: &M, start: [f64; 2], segs: &[Seg]) -> &mut Self {
            let mut p = Vec::new();
            mat(&mut p, frame);
            f(&mut p, &start);
            u(&mut p, segs.len() as u32);
            for s in segs {
                match s {
                    Seg::Line(to) => {
                        u(&mut p, 1);
                        f(&mut p, to);
                    }
                    Seg::Arc(to, c, m, r, flags) => {
                        u(&mut p, 2);
                        u(&mut p, *flags);
                        f(&mut p, to);
                        f(&mut p, c);
                        f(&mut p, m);
                        f(&mut p, &[*r]);
                    }
                    Seg::Spline(fit, params, check, tol) => {
                        u(&mut p, 3);
                        u(&mut p, 0);
                        u(&mut p, fit.len() as u32);
                        u(&mut p, check.len() as u32);
                        f(&mut p, &[*tol]);
                        fit.iter().for_each(|q| f(&mut p, q));
                        f(&mut p, params);
                        check.iter().for_each(|q| f(&mut p, q));
                    }
                }
            }
            self.op(2, p)
        }
        fn circle(&mut self, center: [f64; 2], r: f64) -> &mut Self {
            let mut p = Vec::new();
            mat(&mut p, &ID);
            f(&mut p, &center);
            f(&mut p, &[r]);
            self.op(3, p)
        }
        fn counted(&mut self, code: u32, n: u32) -> &mut Self {
            let mut p = Vec::new();
            u(&mut p, n);
            self.op(code, p)
        }
        fn vecs(&mut self, code: u32, v: &[f64]) -> &mut Self {
            let mut p = Vec::new();
            f(&mut p, v);
            self.op(code, p)
        }
        fn transform(&mut self, m: &M) -> &mut Self {
            let mut p = Vec::new();
            mat(&mut p, m);
            self.op(8, p)
        }
        fn bytes(&self) -> Vec<u8> {
            let mut out = b"RWBP".to_vec();
            u(&mut out, 1);
            u(&mut out, self.records.len() as u32);
            for (code, payload) in &self.records {
                u(&mut out, *code);
                u(&mut out, payload.len() as u32);
                out.extend_from_slice(payload);
            }
            out
        }
    }

    /// A lens section in the plane y = `y`: a flat bottom and a parabolic
    /// top as one spline through five points, checked at the four between.
    fn lens(y: f64, w: f64) -> (M, Vec<Seg>) {
        let frame = [[1., 0., 0., 0.], [0., 0., -1., y], [0., 1., 0., 0.]];
        let at = |t: f64| {
            let x = w * (1.0 - 2.0 * t);
            [x, 3.0 * (1.0 - (x / w).powi(2))]
        };
        let fit = (0..5).map(|i| at(f64::from(i) / 4.0)).collect();
        let params = (0..5).map(|i| f64::from(i) / 4.0).collect();
        let check = (0..4).map(|i| at((f64::from(i) + 0.5) / 4.0)).collect();
        (
            frame,
            vec![Seg::Line([w, 0.]), Seg::Spline(fit, params, check, 0.01)],
        )
    }

    /// A dome (a revolved arc), a plate with a hole (a prism), a lofted
    /// blade (splines) moved by a transform, fused and unified, then cut by
    /// what two cylinders share.
    fn program() -> Vec<u8> {
        let mut p = Program::default();
        let d = 10.0 * std::f64::consts::FRAC_1_SQRT_2;
        p.mark("dome").wire(
            &ID,
            [0., 0.],
            &[
                Seg::Line([10., 0.]),
                Seg::Arc([0., 10.], [0., 0.], [d, d], 10.0, 1),
                Seg::Line([0., 0.]),
            ],
        );
        p.counted(4, 0).vecs(5, &[0., 0., 0., 1., 0., 0.]);
        p.mark("plate").wire(
            &ID,
            [-20., -10.],
            &[
                Seg::Line([20., -10.]),
                Seg::Line([20., 10.]),
                Seg::Line([-20., 10.]),
                Seg::Line([-20., -10.]),
            ],
        );
        p.circle([0., 0.], 4.0).counted(4, 1).vecs(6, &[0., 0., 5.]);
        p.mark("blade");
        for (y, w) in [(0.0, 12.0), (30.0, 6.0)] {
            let (frame, segs) = lens(y, w);
            p.wire(&frame, [-w, 0.], &segs);
        }
        p.counted(7, 2);
        p.transform(&[[1., 0., 0., 0.], [0., 1., 0., 1.], [0., 0., 1., 0.]]);
        p.mark("part").counted(9, 3).op(12, Vec::new());
        p.mark("bore");
        for x in [15.0, 16.0] {
            p.circle([x, 0.], 3.0).counted(4, 0).vecs(6, &[0., 0., 40.]);
        }
        p.counted(11, 2)
            .transform(&[[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., -20.]]);
        p.mark("part").counted(10, 1);
        p.bytes()
    }

    fn expect(what: &str, ok: bool) -> Result<(), String> {
        if ok {
            Ok(())
        } else {
            Err(format!("{what}: unexpected result"))
        }
    }

    fn report(what: &str, solid: &Solid) -> Result<f64, String> {
        let check = solid.check().map_err(|e| e.to_string())?;
        let volume = solid.measure(VOLUME_EPS).map_err(|e| e.to_string())?.volume;
        println!(
            "probe: {what}: volume {volume:.4} mm^3, faces {}",
            check.surface_text()
        );
        check
            .require_sound(1, &[1])
            .map_err(|e| format!("{what}: {e}"))?;
        expect(what, volume > 0.0)?;
        Ok(volume)
    }

    pub fn run() -> Result<(), String> {
        println!(
            "probe: STEP kernel linked: {}, {}",
            rw_occt_sys::LINKED,
            rw_occt_sys::kernel_version()
        );

        let program = program();
        let solid = Solid::build(&program).map_err(|e| e.to_string())?;
        let volume = report("every record and segment kind", &solid)?;
        // More than the plate and the half of the dome above it, less than
        // all three parts whole.
        let plate = (800.0 - 16.0 * PI) * 5.0;
        expect("volume", volume > plate && volume < plate + 4000.0)?;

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
        let back_volume = report("read back", &back)?;
        expect(
            "read back volume",
            ((back_volume - volume) / volume).abs() <= 1e-9,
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
