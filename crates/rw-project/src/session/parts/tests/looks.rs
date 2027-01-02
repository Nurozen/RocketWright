//! Looks of a part: given to one recess of a light strip, on every copy the
//! pattern makes of it, in its row, in the rocket and in a 3MF file.

use std::io::Read;

use rw_api::ExportFormat;
use rw_model::components::appearance;
use rw_model::{PartLook, PatchOp};
use rw_part::document::RefKind;
use rw_part::mesh::MeshFile;
use rw_part::worker::Named;
use serde_json::{Value, json};

use super::commands::{done, edit, export_of, get, to};
use super::*;

/// The floor of the first recess, as the CAD worker names it.
const FLOOR: &str = "f45:point:p43:bore:base";
const BODY: &str = "f18";

fn copy(n: usize) -> String {
    match n {
        0 => FLOOR.to_owned(),
        n => format!("{FLOOR}@f46({n})"),
    }
}

/// The light strip, with a floor for each LED as the CAD worker answers, and
/// the first two of them as faces of the mesh.
fn strip(tag: &str) -> (TempDir, Arc<Fake>, Session) {
    let d = TempDir::new(tag);
    fixture_project(d.path());
    let text = include_str!("../../../../../rw-part/tests/data/light_strip.part.toml");
    write(&d, &file("strip"), text);
    let cad = Fake::new();
    *cad.rework.lock().unwrap() = Some(Box::new(|asked, built, payload| {
        let count = asked.part.values["/params/led_count/value"] as usize;
        let floor = built.named[0].clone();
        assert_eq!((floor.kind, floor.body.as_str()), (RefKind::Face, BODY));
        let floors = (0..count).map(|n| Named {
            name: copy(n),
            label: format!("floor {n}"),
            ..floor.clone()
        });
        built.named.splice(0..0, floors);
        let mut mesh = MeshFile::decode(payload).unwrap();
        mesh.faces[5].name = copy(0);
        mesh.faces[3].name = copy(1);
        *payload = mesh.encode().unwrap();
        built.meshes[0].key = blake3::hash(payload).to_hex().to_string();
        built.meshes[0].bytes = payload.len() as u64;
    }));
    let mut s = open_with(&d, &cad);
    s.fill_parts().unwrap();
    let ops = json!([
        { "op": "set_appearance", "on": [{ "body": BODY }], "look": { "color": "#f4f4f0" } },
        { "op": "set_appearance", "on": [{ "face": FLOOR }],
          "look": { "color": "#ffb000", "emission": "#fff2d8", "emission_strength": 3 } }
    ]);
    assert!(done(&mut s, "strip", ops).problems.is_empty());
    (d, cad, s)
}

/// The faces that glow, as somebody who draws the part finds them.
fn glowing(looks: &[PartLook], names: usize) -> usize {
    (0..names)
        .filter(|n| {
            let p = appearance::face(None, looks, BODY, &copy(*n));
            p.emission == [0xff, 0xf2, 0xd8] && p.emission_strength == 3.0
        })
        .count()
}

#[test]
fn sixteen_floors_glow_and_twelve_after_the_count_changes() {
    let (d, _, mut s) = strip("pk-count");
    let looks = |s: &Session| s.model.parts["strip"].row.clone().unwrap().looks;
    assert_eq!(glowing(&looks(&s), 40), 16);
    assert_eq!(looks(&s)[0].bodies, [BODY]);
    // The document has it once.
    assert_eq!(get(&mut s, "strip").appearances.len(), 2);
    assert_true(&d, &s);
    let ops = json!([{ "op": "set_param", "name": "led_count", "value": 12 }]);
    done(&mut s, "strip", ops);
    assert_eq!(glowing(&looks(&s), 40), 12);
    assert_eq!(looks(&s)[1].faces.len(), 12);
    assert_true(&d, &s);

    // In the rocket each copy has as many as it is given.
    let place = |count: usize| {
        json!({ "type": "part", "document": "strip", "mass": "8 g",
            "params": { "led_count": count }, "attach": { "to": "body.fore", "at": "fore" } })
    };
    let ops: Vec<PatchOp> = serde_json::from_value(json!([
        { "op": "add", "path": "/c/short", "value": place(5) },
        { "op": "add", "path": "/c/long", "value": place(20) }
    ]))
    .unwrap();
    let add = Command::ModelPatch(ModelPatchIn {
        ops,
        dry_run: false,
        solids: false,
        label: None,
    });
    s.execute(&add, &ctx()).unwrap();
    for (id, count) in [("short", 5), ("long", 20)] {
        let p = s.placed_states()[id].0.clone();
        assert_eq!(glowing(&p.solid.unwrap().looks, 40), count, "{id}");
    }
    assert_true(&d, &s);
}

#[test]
fn a_look_whose_face_is_gone_is_told_and_does_not_stop_an_edit() {
    let (_d, _, mut s) = strip("pk-lost");
    let ops = json!([{ "op": "set_appearance", "on": [{ "face": copy(15) }],
        "look": { "color": "#ff0000" } }]);
    done(&mut s, "strip", ops);
    let fewer = json!([{ "op": "set_param", "name": "led_count", "value": 12 }]);
    let out = edit(&mut s, "strip", fewer);
    assert!(out.applied, "{:?}", out.refused);
    let codes: Vec<&str> = out.problems.iter().map(|d| d.code.as_str()).collect();
    assert_eq!(codes, ["RW-W079"]);
    let told = get(&mut s, "strip").diagnostics;
    assert!(told.iter().any(|d| d.code == "RW-W079"), "{told:?}");
}

#[test]
fn a_3mf_file_has_the_colors_of_the_faces() {
    let (d, _, mut s) = strip("pk-3mf");
    let model = |rel: &str| {
        let bytes = std::fs::read(d.path().join(rel)).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let mut text = String::new();
        let mut file = zip.by_name("3D/3dmodel.model").unwrap();
        file.read_to_string(&mut text).unwrap();
        text
    };
    export_of(&mut s, "strip", to(ExportFormat::ThreeMf, "out/strip.3mf")).unwrap();
    let text = model("out/strip.3mf");
    let attr = |line: &str, name: &str| -> Option<String> {
        let (_, rest) = line.split_once(&format!(" {name}=\""))?;
        Some(rest.split_once('"')?.0.to_owned())
    };
    let lines = |tag: &str| -> Vec<&str> { text.lines().filter(|l| l.starts_with(tag)).collect() };
    let palette: Vec<String> = (lines("<base ").iter())
        .map(|l| attr(l, "displaycolor").unwrap())
        .collect();
    let of = |index: Option<String>| palette[index.unwrap().parse::<usize>().unwrap()].as_str();
    let whole = of(attr(lines("<object ")[0], "pindex"));
    let colors: Vec<&str> = (lines("<triangle ").iter())
        .map(|l| match attr(l, "pid") {
            Some(_) => of(attr(l, "p1")),
            None => whole,
        })
        .collect();
    let (white, amber) = ("#F4F4F0", "#FFB000");
    // Two triangles for each side of the cube; the floors are its fourth and
    // its sixth.
    let want: Vec<&str> = [white, white, white, amber, white, amber]
        .into_iter()
        .flat_map(|c| [c, c])
        .collect();
    assert_eq!(colors, want);

    // Without looks there are no colours in the file.
    let off: Vec<Value> = [json!({ "body": BODY }), json!({ "face": FLOOR })]
        .map(|on| json!({ "op": "set_appearance", "on": [on] }))
        .into();
    done(&mut s, "strip", off.into());
    export_of(&mut s, "strip", to(ExportFormat::ThreeMf, "out/plain.3mf")).unwrap();
    assert!(!model("out/plain.3mf").contains("pid"));
}
