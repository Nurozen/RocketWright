//! `rw cad`: the CAD worker behind custom parts.

use rw_api::CadDoctorOut;

use super::{CmdResult, Outcome, usage};

/// `rw cad doctor`: the worker this program would start, tried in this
/// process. Never forwarded: another owner of the project may be another build.
pub fn doctor() -> CmdResult {
    let out = rw_project::cad::doctor(&rw_project::CadSupervisor::default());
    let human = human(&out);
    let ok = out.ok;
    let value = serde_json::to_value(out).map_err(|e| usage(e.to_string()))?;
    Ok(Outcome { value, human, ok })
}

fn human(d: &CadDoctorOut) -> String {
    let mut lines = vec![format!("kernel pin  {}", d.expected_pin)];
    lines.push(match &d.worker {
        Some(path) => format!("worker      {path}"),
        None => "worker      not found".to_string(),
    });
    if let Some(h) = &d.handshake {
        lines.push(format!(
            "handshake   ok (protocol {}, {})",
            h.protocol, h.kernel_pin
        ));
    }
    if let Some(k) = &d.kernel {
        lines.push(format!(
            "kernel      SolidCraft {}, SolidCore {}",
            k.solidcraft, k.solidcore
        ));
    }
    if let Some(c) = &d.cube {
        lines.push(format!(
            "test cube   {} mm^3 (exact: {})",
            c.volume_mm3, c.expected_mm3
        ));
    }
    match &d.error {
        None => lines.push("custom parts work here".to_string()),
        Some(e) => {
            let code = serde_json::to_value(e.code).unwrap_or_default();
            lines.push(format!(
                "error: {}: {}",
                code.as_str().unwrap_or("?"),
                e.message
            ));
            lines.extend(e.hint.iter().map(|h| format!("hint: {h}")));
        }
    }
    if let Some(text) = &d.worker_stderr {
        lines.push(format!("the worker wrote:\n{text}"));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use rw_api::{CadCube, CadHandshake, CadKernel};

    #[test]
    fn a_healthy_report_names_every_step() {
        let text = human(&CadDoctorOut {
            ok: true,
            expected_pin: "v1.2.3@abc".into(),
            worker: Some("/opt/rw-cad-worker".into()),
            handshake: Some(CadHandshake {
                protocol: 2,
                kernel_pin: "v1.2.3@abc".into(),
            }),
            kernel: Some(CadKernel {
                solidcraft: "1.2.3".into(),
                solidcore: "0.4.0".into(),
            }),
            cube: Some(CadCube {
                volume_mm3: 1000.0,
                expected_mm3: 1000.0,
            }),
            error: None,
            worker_stderr: None,
        });
        assert_eq!(
            text,
            "kernel pin  v1.2.3@abc\n\
             worker      /opt/rw-cad-worker\n\
             handshake   ok (protocol 2, v1.2.3@abc)\n\
             kernel      SolidCraft 1.2.3, SolidCore 0.4.0\n\
             test cube   1000 mm^3 (exact: 1000)\n\
             custom parts work here"
        );
    }
}
