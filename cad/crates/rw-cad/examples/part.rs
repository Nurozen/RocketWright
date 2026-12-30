//! Builds one part document without the product, for the print judge and for
//! looking at a part's names.
//!
//! ```text
//! cargo run --release -p rw-cad --example part -- DOCUMENT OUT_DIR [NAME=VALUE ...]
//! ```
//!
//! Writes `<stem>.step`, `<stem>.stl`, `<stem>.rwmesh` (one per body, numbered
//! after the first) and `<stem>.json`: each feature's status and time, the
//! bodies, the frames and every name. It ends with 1 when a feature failed.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

use rw_cad::{Built, Status, build, result, values};
use rw_part::mesh::MeshFile;
use serde_json::{Value, json};

/// How far a triangle may be from the real surface, in mm.
const CHORD: f64 = 0.02;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // The kernel recurses deeper than a default thread allows.
    let run = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || run(&args));
    match run.map(std::thread::JoinHandle::join) {
        Ok(Ok(Ok(true))) => ExitCode::SUCCESS,
        Ok(Ok(Ok(false))) => ExitCode::FAILURE,
        Ok(Ok(Err(e))) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
        _ => ExitCode::from(2),
    }
}

fn run(args: &[String]) -> Result<bool, String> {
    let [document, out, sets @ ..] = args else {
        return Err("usage: part DOCUMENT OUT_DIR [NAME=VALUE ...]".into());
    };
    let text = std::fs::read_to_string(document).map_err(|e| format!("{document}: {e}"))?;
    let name = Path::new(document).file_name().and_then(|n| n.to_str());
    let name = name.ok_or("the document has no name")?;
    let stem = name.strip_suffix(".part.toml").unwrap_or(name);
    let doc = rw_part::document::parse(&rw_part::document::path_of(stem), &text)
        .map_err(|d| d.iter().map(|d| format!("{d:?}\n")).collect::<String>())?;
    let sets = sets.iter().map(|s| {
        let (n, v) = s
            .split_once('=')
            .ok_or(format!("`{s}` is not NAME=VALUE"))?;
        Ok((n.to_owned(), v.to_owned()))
    });
    let sets: Vec<(String, String)> = sets.collect::<Result<_, String>>()?;
    let numbers = values::resolve(&doc, &sets)?;
    let start = Instant::now();
    let clock = move || start.elapsed().as_secs_f64() * 1e3;
    let built = build(&doc, &numbers, &clock);
    let took = clock();

    std::fs::create_dir_all(out).map_err(|e| format!("{out}: {e}"))?;
    let write = |end: &str, bytes: &[u8]| {
        let path = Path::new(out).join(format!("{stem}{end}"));
        std::fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))
    };
    let mut triangles = 0;
    if !built.bodies().is_empty() {
        let step = built.step(&doc.name).map_err(|e| e.message)?;
        write(".step", step.as_bytes())?;
        let meshes = built.meshes(CHORD).map_err(|e| e.message)?;
        for (n, (_, m)) in meshes.iter().enumerate() {
            triangles += m.triangles.len();
            let end = if n == 0 {
                ".rwmesh".to_owned()
            } else {
                format!(".{}.rwmesh", n + 1)
            };
            write(&end, &m.encode().map_err(|e| e.to_string())?)?;
        }
        write(".stl", &stl(meshes.iter().map(|(_, m)| m)))?;
    }
    let report = report(&built, took, triangles)?;
    let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
    write(".json", text.as_bytes())?;
    let mut good = true;
    for o in &built.outcomes {
        if let Status::Failed(e) = &o.status {
            eprintln!("{}: {} ({})", o.id, e.message, e.code.name());
            good = false;
        }
    }
    for w in &built.warnings {
        eprintln!(
            "warning: {}: {}",
            w.feature.as_deref().unwrap_or("-"),
            w.message
        );
    }
    Ok(good)
}

/// A binary STL of every body. The product writes its own from the mesh; this
/// one is only for the judge.
fn stl<'a>(meshes: impl Iterator<Item = &'a MeshFile>) -> Vec<u8> {
    let mut body = Vec::new();
    let mut n = 0u32;
    for m in meshes {
        for t in &m.triangles {
            let p = t.map(|i| m.positions[i as usize]);
            let normal = result::triangle_normal(p.map(|p| p.map(f64::from)));
            for corner in [normal.map(|c| c as f32), p[0], p[1], p[2]] {
                for c in corner {
                    body.extend(c.to_le_bytes());
                }
            }
            body.extend([0, 0]);
            n += 1;
        }
    }
    let mut out = vec![0; 80];
    out.extend(n.to_le_bytes());
    out.extend(body);
    out
}

fn report(built: &Built, took: f64, triangles: usize) -> Result<Value, String> {
    let features: Vec<Value> = (built.outcomes.iter())
        .map(|o| {
            let (status, code, message) = match &o.status {
                Status::Ok => ("ok", "", ""),
                Status::Suppressed => ("suppressed", "", ""),
                Status::Failed(e) => ("failed", e.code.name(), e.message.as_str()),
            };
            json!({"id": o.id, "status": status, "code": code, "message": message, "ms": o.ms})
        })
        .collect();
    let bodies = built.body_reports().map_err(|e| e.message)?;
    let bodies: Vec<Value> = (bodies.iter())
        .map(|b| {
            json!({"name": b.name, "volume": b.volume, "area": b.area, "center": b.center,
                   "inertia": b.inertia, "min": b.min, "max": b.max})
        })
        .collect();
    let frames: Vec<Value> = (built.frames().iter())
        .map(|(id, f)| json!({"id": id, "origin": f.origin, "x": f.x, "z": f.z}))
        .collect();
    let names = built.names();
    let list = |l: &[result::Listed]| -> Vec<Value> {
        l.iter()
            .map(|n| json!({"body": n.body, "name": n.name, "label": n.label, "exact": n.exact}))
            .collect()
    };
    let sketches: Vec<Value> = (built.sketches.iter())
        .map(|s| json!({"id": s.id, "freedom": format!("{:?}", s.freedom)}))
        .collect();
    Ok(json!({
        "ms": took,
        "triangles": triangles,
        "features": features,
        "bodies": bodies,
        "frames": frames,
        "sketches": sketches,
        "records": built.records,
        "faces": list(&names.faces),
        "edges": list(&names.edges),
        "vertices": list(&names.vertices),
    }))
}
