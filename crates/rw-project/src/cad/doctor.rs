//! `rw cad doctor`: does this build have a CAD worker that works?

use rw_api::{ApiError, ApiErrorCode, CadCube, CadDoctorOut, CadHandshake, CadKernel};
use rw_part::worker::{CadError, CadErrorCode, Call, Output, PROBE_CUBE_MM, PROTOCOL};

use super::{CadRequest, CadRole, CadService};

/// How far from the exact volume the kernel may measure the test cube. It
/// integrates to about 1e-8.
const CUBE_TOLERANCE: f64 = 1e-6;

/// A CAD failure as the API reports it: the one place the two are matched.
///
/// Many worker codes share an API code, so where the API code says less, the
/// message opens with the worker's.
pub fn api_error(e: CadError) -> ApiError {
    use CadErrorCode as Cad;
    let code = match e.code {
        Cad::Unavailable | Cad::ProtocolMismatch | Cad::PinMismatch => ApiErrorCode::CadUnavailable,
        Cad::Deadline | Cad::Memory | Cad::WorkerDied | Cad::BadReply | Cad::BadRequest => {
            ApiErrorCode::CadFailed
        }
        Cad::Superseded => ApiErrorCode::Conflict,
        Cad::TooLarge => ApiErrorCode::InvalidInput,
    };
    ApiError {
        code,
        message: match e.code {
            Cad::Unavailable => e.message,
            _ => e.to_string(),
        },
        hint: e.hint.or_else(|| Some(advice(e.code).to_owned())),
        diagnostics: Vec::new(),
        outcome: None,
    }
}

/// What to do about a fault nobody said more of.
fn advice(code: CadErrorCode) -> &'static str {
    use CadErrorCode as Cad;
    match code {
        Cad::Unavailable | Cad::ProtocolMismatch | Cad::PinMismatch => CadError::BUILD_HINT,
        Cad::Deadline | Cad::Memory => {
            "ask for less at once: fewer copies in a pattern, fewer edges in a fillet, or suppress the features after the one that is slow"
        }
        Cad::WorkerDied => {
            "try it once more; if the worker ends again, the last feature that changed is the likely cause: suppress it or give it other values"
        }
        Cad::Superseded => "a newer request took its place; ask again if this one is still wanted",
        Cad::TooLarge => "split the call into smaller ones",
        Cad::BadReply | Cad::BadRequest => "the CAD worker is at fault; `rw cad doctor` tests it",
    }
}

/// Finds the worker, greets it and has its kernel build a cube. Stops at the
/// first step that fails and reports the ones before it. Blocks as
/// [`CadService::call`] does.
pub fn doctor(cad: &dyn CadService) -> CadDoctorOut {
    let mut out = CadDoctorOut {
        ok: false,
        expected_pin: cad.kernel_pin().to_string(),
        worker: None,
        handshake: None,
        kernel: None,
        cube: None,
        error: None,
        worker_stderr: None,
    };
    match examine(cad, &mut out) {
        Ok(()) => out.ok = true,
        Err(e) => {
            out.worker_stderr = e
                .detail
                .as_deref()
                .and_then(|d| d["stderr"].as_str())
                .filter(|s| !s.is_empty())
                .map(String::from);
            out.error = Some(api_error(e));
        }
    }
    out
}

fn examine(cad: &dyn CadService, out: &mut CadDoctorOut) -> Result<(), CadError> {
    out.worker = Some(cad.find_worker()?.display().to_string());
    let ask = |call| {
        let answer = cad.call(CadRequest::new(CadRole::Batch, call))?;
        Ok(answer.output)
    };
    // A worker is greeted before its first request, and one whose protocol or
    // pin is not ours is refused there, so an answer means both are ours.
    ask(Call::Ping)?;
    out.handshake = Some(CadHandshake {
        protocol: PROTOCOL,
        kernel_pin: out.expected_pin.clone(),
    });
    let info = match ask(Call::KernelInfo)? {
        Output::KernelInfo(info) => info,
        other => return Err(wrong(format!("`kernel_info` was answered with {other:?}"))),
    };
    out.kernel = Some(CadKernel {
        solidcraft: info.solidcraft,
        solidcore: info.solidcore,
    });
    let expected = PROBE_CUBE_MM.powi(3);
    out.cube = Some(CadCube {
        volume_mm3: info.cube_mm3,
        expected_mm3: expected,
    });
    // Written so that a NaN fails.
    if (info.cube_mm3 - expected).abs() <= expected * CUBE_TOLERANCE {
        Ok(())
    } else {
        Err(wrong(format!(
            "the kernel measured a {PROBE_CUBE_MM} mm cube as {} mm^3, not {expected}",
            info.cube_mm3
        )))
    }
}

fn wrong(message: String) -> CadError {
    CadError::new(CadErrorCode::BadReply, message).with_hint(CadError::BUILD_HINT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cad::CadAnswer;
    use rw_part::worker::KernelInfo;
    use std::path::PathBuf;

    #[test]
    fn a_failure_keeps_its_own_code_and_its_hint() {
        let api = |code| api_error(CadError::new(code, "why").with_hint("do this"));
        let e = api(CadErrorCode::Unavailable);
        assert_eq!(e.code, ApiErrorCode::CadUnavailable);
        assert_eq!(e.message, "why");
        assert_eq!(e.hint.as_deref(), Some("do this"));
        assert_eq!(
            serde_json::to_value(e.code).unwrap(),
            CadErrorCode::Unavailable.as_str()
        );
        let e = api(CadErrorCode::PinMismatch);
        assert_eq!(e.code, ApiErrorCode::CadUnavailable);
        assert_eq!(e.message, "cad_pin_mismatch: why");
        let e = api(CadErrorCode::Deadline);
        assert_eq!(e.code, ApiErrorCode::CadFailed);
        assert_eq!(e.message, "cad_deadline: why");
        assert_eq!(api(CadErrorCode::Superseded).code, ApiErrorCode::Conflict);
    }

    /// A kernel that measures a cube as `0`.
    struct Kernel(f64);

    impl CadService for Kernel {
        fn call(&self, request: CadRequest) -> Result<CadAnswer, CadError> {
            let output = match request.call {
                Call::KernelInfo => Output::KernelInfo(KernelInfo {
                    solidcraft: "1".into(),
                    solidcore: "2".into(),
                    cube_mm3: self.0,
                }),
                _ => Output::Pong { pid: 1 },
            };
            Ok(CadAnswer {
                output,
                payload: Vec::new(),
            })
        }

        fn find_worker(&self) -> Result<PathBuf, CadError> {
            Ok("/worker".into())
        }
    }

    #[test]
    fn a_kernel_that_measures_wrongly_is_not_ok() {
        assert!(doctor(&Kernel(1_000.000_1)).ok);
        for volume in [0.0, 999.9, f64::NAN] {
            let out = doctor(&Kernel(volume));
            assert!(!out.ok, "{volume}");
            assert!(out.kernel.is_some() && out.cube.is_some());
            assert_eq!(out.error.unwrap().code, ApiErrorCode::CadFailed);
        }
    }
}
