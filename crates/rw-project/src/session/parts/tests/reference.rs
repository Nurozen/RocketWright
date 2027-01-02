//! The ten solids the rocket's own STEP export is judged by, made by the CAD
//! kernel in the place of OpenCascade: the same trees, the same lowering, the
//! same numbers to meet. A report on what the kernel could take over (R1.7) as
//! well as a test of the lowering in the worker. `RW_STEP_CASES_OUT=<dir>` keeps
//! the files for an outside reader to judge.

use rw_part::worker::{
    BodyFile, Call, ComponentShape, ComponentSolid, ExportSolids, Output, PlacedSolid, ReadBody,
    STAY, SolidScene, SolidSource,
};
use rw_solid::brep::lower;
use rw_solid::tree::{Node, snap_mm};

use super::*;
use crate::cad::{CadAnswer, CadConfig, CadRequest, CadRole, CadService, CadSupervisor};

#[path = "../../../../../rw-occt-sys/tests/support/solids.rs"]
mod solids;
use solids::{CASES, Reference, SIZE, SIZE_AIRFOIL_Z, TOL, translate};

/// The solid of `tree` as a STEP file, and what the worker says is in it.
fn written(cad: &CadSupervisor, name: &str, tree: &Node) -> Result<CadAnswer, String> {
    let program = lower(tree, TOL).map_err(|e| e.to_string())?;
    let program = serde_json::to_value(&program).unwrap();
    let solid = ComponentSolid {
        name: String::new(),
        program: serde_json::from_value(program).map_err(|e| e.to_string())?,
        copies: vec![STAY],
    };
    let scene = SolidScene {
        parts: Vec::new(),
        shapes: vec![ComponentShape {
            id: name.to_owned(),
            solids: vec![solid],
        }],
        solids: vec![PlacedSolid {
            id: name.to_owned(),
            of: SolidSource::Shape { shape: 0 },
            pose: STAY,
        }],
    };
    let product = name.to_owned();
    let call = Call::ExportSolids(Box::new(ExportSolids { scene, product }));
    (cad.call(CadRequest::new(CadRole::Batch, call))).map_err(|e| e.message)
}

/// Makes one, and says what it is; or what is wrong with it.
fn made(cad: &CadSupervisor, case: &Reference) -> Result<String, String> {
    let near = |what: &str, got: f64, want: f64, most: f64| {
        let ok = (got - want).abs() <= most;
        ok.then_some(())
            .ok_or_else(|| format!("{what} {got}, not {want}"))
    };
    let of = |a: &CadAnswer| match &a.output {
        Output::SolidsExported(said) => Ok(said.clone()),
        other => Err(format!("{other:?}")),
    };
    // Where it is printed: on z = 0, its box about the origin.
    let tree = (case.build)();
    let first = of(&written(cad, case.name, &tree)?)?;
    let [b] = first.bodies.as_slice() else {
        return Err(format!("{} bodies", first.bodies.len()));
    };
    let to = [
        snap_mm(-(b.min[0] + b.max[0]) / 2.0),
        snap_mm(-(b.min[1] + b.max[1]) / 2.0),
        snap_mm(-b.min[2]),
    ];
    let answer = written(cad, case.name, &translate(tree, to))?;
    if let Some(dir) = std::env::var_os("RW_STEP_CASES_OUT").filter(|d| !d.is_empty()) {
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{}.step", case.name)), &answer.payload).unwrap();
    }
    let said = of(&answer)?;
    let b = &said.bodies[0];
    near(
        "volume",
        b.volume,
        case.volume,
        case.volume_rel * case.volume,
    )?;
    for a in 0..3 {
        let most = if case.name == "fin-airfoil" && a == 2 {
            SIZE_AIRFOIL_Z
        } else {
            SIZE
        };
        near("size", b.max[a] - b.min[a], case.size[a], most)?;
    }
    // Not more faces than the drawing has. This kernel makes one of the two
    // sides of an airfoil, round its nose.
    let faces: u32 = said.faces_by_surface.values().sum();
    let wanted = case
        .faces
        .split(", ")
        .map(|f| f.rsplit_once(':').unwrap().1);
    let wanted: u32 = wanted.map(|n| n.parse::<u32>().unwrap()).sum();
    if faces > wanted {
        return Err(format!("{:?}, not {}", said.faces_by_surface, case.faces));
    }

    let file = BodyFile::new("back", &answer.payload);
    let read = CadRequest::new(CadRole::Batch, Call::ReadBody(Box::new(ReadBody { file })))
        .with_payload(answer.payload.clone());
    let Output::BodyRead(back) = (cad.call(read))
        .map_err(|e| format!("not read back: {}", e.message))?
        .output
    else {
        return Err("not read back".to_owned());
    };
    near("read back", back.volume, b.volume, 1e-7 * b.volume)?;
    if back.bodies.len() != 1 {
        return Err(format!("{} bodies read back", back.bodies.len()));
    }
    Ok(format!(
        "volume {:.4} ({:+.1e} of it off), {:?}, {} bytes",
        b.volume,
        b.volume / case.volume - 1.0,
        said.faces_by_surface,
        answer.payload.len()
    ))
}

#[test]
fn the_kernel_makes_the_reference_solids_of_the_step_export() {
    if !real::kernel() {
        return;
    }
    let cad = CadSupervisor::new(CadConfig::default());
    let mut failed = Vec::new();
    for case in &CASES {
        let said = made(&cad, case);
        println!("{}: {said:?}", case.name);
        if said.is_err() {
            failed.push(case.name);
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
}
