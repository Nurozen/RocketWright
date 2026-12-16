//! What only the evaluated solid knows, through a session on edited copies
//! of `fixtures/printable-kit`: where a part that a cut has trimmed rests
//! on the bed (R2.5), a part a cut splits into pieces (`RW-W302`), and the
//! sealed cavities a cut leaves (`RW-W304`). Every export path reads them
//! from the same evaluation: STL, 3MF, the preview, the dry run, the whole
//! rocket and, with the backend, STEP.

use std::f64::consts::PI;
use std::path::Path;

use rw_api::{CallCtx, Command, Origin, Response};

use super::*;
use crate::testutil::TempDir;
use crate::{Session, SessionOptions};

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let dst = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &dst);
        } else {
            std::fs::copy(e.path(), &dst).unwrap();
        }
    }
}

/// A session on a copy of the kit whose model text `edit` has changed.
fn kit_with(tag: &str, edit: impl FnOnce(String) -> String) -> (TempDir, Session) {
    let d = TempDir::new(tag);
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/printable-kit");
    copy_dir(&from, d.path());
    let source = d.path().join("rocket.rw.toml");
    let text = std::fs::read_to_string(&source).unwrap();
    std::fs::write(&source, edit(text)).unwrap();
    let s = Session::open(d.path(), SessionOptions::writer()).unwrap();
    (d, s)
}

/// `text` with `from` replaced once; `from` must be there.
fn replaced(text: &str, from: &str, to: &str) -> String {
    assert!(text.contains(from), "the kit no longer holds {from:?}");
    text.replacen(from, to, 1)
}

/// A 3 mm Ø94 cut on the bulkhead (Ø94 x 6), aft face to aft face: what
/// is left is the bulkhead's fore 3 mm (finding C6).
const TRIM: &str = r#"
[c.trim]
type = "bulkhead"
name = "Trim"
attach = { to = "bulkhead.aft", at = "aft" }
cut = true
length = "3 mm"
od = "94 mm"
"#;

/// The kit's vents line.
const VENTS_AT: &str = r#"attach = { to = "ring_fwd.fore", at = "fore", radial = "33 mm" }"#;

/// The kit's vents, 2 mm long and 2 mm into the 6 mm ring: three holes
/// sealed inside it (finding C10).
fn sealed_vents(text: String) -> String {
    let text = replaced(
        &text,
        VENTS_AT,
        r#"attach = { to = "ring_fwd.fore", at = "fore", offset = "2 mm", radial = "33 mm" }"#,
    );
    let vents = text.find("[c.vents]").unwrap();
    let (head, tail) = text.split_at(vents);
    format!(
        "{head}{}",
        replaced(tail, "length = \"6 mm\"", "length = \"2 mm\"")
    )
}

/// The kit's vents replaced by one coaxial ring cut, od 70, id 60, through
/// the whole ring: the forward ring falls into two rings (finding C9).
fn split_ring(text: String) -> String {
    let vents = &text[text.find("[c.vents]").unwrap()..text.find("[c.boattail]").unwrap()];
    let cut = "[c.vents]\ntype = \"centering_ring\"\nname = \"Groove\"\n\
               attach = { to = \"ring_fwd.fore\", at = \"fore\" }\ncut = true\n\
               length = \"6 mm\"\nod = \"70 mm\"\nid = \"60 mm\"\n\n";
    replaced(&text, vents, cut)
}

fn call(s: &mut Session, i: ExportFileIn) -> Result<ExportOut, ApiError> {
    let ctx = CallCtx {
        origin: Origin::Cli,
        thread: None,
        tool_call: None,
        label: None,
    };
    match s.execute(&Command::ExportFile(i), &ctx)? {
        Response::ExportFile(o) => Ok(o),
        other => panic!("{other:?}"),
    }
}

fn dry(format: ExportFormat, ids: &[&str]) -> ExportFileIn {
    ExportFileIn {
        format,
        components: ids.iter().map(|s| (*s).to_string()).collect(),
        dry_run: true,
        ..ExportFileIn::default()
    }
}

fn run(s: &mut Session, i: ExportFileIn) -> ExportOut {
    call(s, i).unwrap_or_else(|e| panic!("{e:?}"))
}

/// A component's length along the body axis, mm, as the model has it.
fn model_length_mm(s: &Session, id: &str) -> f64 {
    let (model, _) = s.evaluated(None).unwrap();
    let c = model.components.iter().find(|c| c.id == id).unwrap();
    (c.x_aft - c.x_fore) * 1.0e3
}

fn codes(o: &ExportOut) -> Vec<&str> {
    o.diagnostics.iter().map(|d| d.code.as_str()).collect()
}

fn message<'a>(o: &'a ExportOut, code: &str) -> &'a str {
    o.diagnostics
        .iter()
        .find(|d| d.code == code)
        .map(|d| d.message.as_str())
        .unwrap_or_else(|| panic!("no {code}: {:?}", o.diagnostics))
}

/// R2.5 in print placement: the solid's box rests on `z = 0` and is
/// centred on `centre` in X and Y (its 3MF build-item offset).
fn rests(solid: &ExportedSolid, centre: [f64; 2], what: &str) {
    assert_eq!(solid.min_mm[2], 0.0, "{what}: {solid:?}");
    for (a, c) in centre.iter().enumerate() {
        let mid = 0.5 * (solid.min_mm[a] + solid.max_mm[a]);
        assert!((mid - c).abs() <= 1.0e-6, "{what} axis {a}: {solid:?}");
    }
}

/// C6: a cut that takes off an end face leaves the part on the bed, not
/// where the uncut part's end was; its size is the model's length less the
/// cut's.
#[test]
fn a_part_trimmed_by_a_cut_rests_on_the_bed() {
    let (_d, mut s) = kit_with("ev-trim", |t| format!("{t}{TRIM}"));
    let left = model_length_mm(&s, "bulkhead") - model_length_mm(&s, "trim");
    assert!((left - 3.0).abs() < 1.0e-9, "{left}");

    let o = run(&mut s, dry(ExportFormat::Stl, &["bulkhead"]));
    let solid = &o.solids[0];
    assert_eq!(solid.cuts, 1);
    rests(solid, [0.0; 2], "stl");
    assert!((solid.size_mm[2] - left).abs() <= 1.0e-6, "{solid:?}");
    assert!((solid.max_mm[2] - left).abs() <= 1.0e-6, "{solid:?}");

    // The preview draws what the dry run reports.
    let preview = s
        .export_preview(&dry(ExportFormat::Stl, &["bulkhead"]))
        .unwrap();
    assert_eq!(
        (preview.solids[0].min_mm, preview.solids[0].max_mm),
        (solid.min_mm, solid.max_mm)
    );

    // Several objects on one bed: each rests, and neighbours keep the gap
    // between their real boxes.
    let o = run(
        &mut s,
        dry(ExportFormat::ThreeMf, &["ring_aft", "bulkhead"]),
    );
    let [ring, bulkhead] = &o.solids[..] else {
        panic!("{:?}", o.solids);
    };
    rests(
        bulkhead,
        [0.5 * (bulkhead.min_mm[0] + bulkhead.max_mm[0]), 0.0],
        "3mf",
    );
    assert_eq!(ring.min_mm[2], 0.0);
    assert!((bulkhead.size_mm[2] - left).abs() <= 1.0e-6, "{bulkhead:?}");
    let gap = bulkhead.min_mm[0] - ring.max_mm[0];
    assert!(
        (gap - rw_solid::plan::BED_GAP_MM).abs() <= 1.0e-6,
        "gap {gap}: {:?}",
        o.solids
    );
    let preview = s
        .export_preview(&dry(ExportFormat::ThreeMf, &["ring_aft", "bulkhead"]))
        .unwrap();
    for (p, solid) in preview.solids.iter().zip(&o.solids) {
        assert_eq!((p.min_mm, p.max_mm), (solid.min_mm, solid.max_mm));
    }

    // Design placement stays in the body frame: the cut part is where the
    // model puts it.
    let o = run(
        &mut s,
        ExportFileIn {
            placement: Some(ExportPlacement::Design),
            ..dry(ExportFormat::Stl, &["bulkhead"])
        },
    );
    let (model, _) = s.evaluated(None).unwrap();
    let c = model
        .components
        .iter()
        .find(|c| c.id == "bulkhead")
        .unwrap();
    assert!((o.solids[0].min_mm[0] - c.x_fore * 1.0e3).abs() <= 1.0e-6);
    assert!((o.solids[0].max_mm[0] - (c.x_fore * 1.0e3 + left)).abs() <= 1.0e-6);
}

/// C6 across the side: vents moved out to 42 mm notch the ring's outer
/// surface, so its real box is narrower on one side than the uncut ring's.
/// Print placement centres the real box.
#[test]
fn a_part_notched_on_one_side_is_centred_on_its_real_box() {
    let (_d, mut s) = kit_with("ev-notch", |t| {
        replaced(&t, VENTS_AT, &VENTS_AT.replace("33 mm", "42 mm"))
    });
    let o = run(&mut s, dry(ExportFormat::Stl, &["ring_fwd"]));
    let ring = &o.solids[0];
    rests(ring, [0.0; 2], "stl");
    // Each hole (r 9, 42 out) meets the outer circle (R 47) where
    // cos(phi) = (R^2 + d^2 - r^2) / (2 R d): the notched side reaches
    // R cos(phi) from the axis instead of R.
    let (big, d, r) = (47.0_f64, 42.0_f64, 9.0_f64);
    let reach = big * (big * big + d * d - r * r) / (2.0 * big * d);
    let narrow = ring.size_mm[0].min(ring.size_mm[1]);
    let tolerance = o.options.as_ref().unwrap().tolerance_mm;
    assert!(
        (narrow - (big + reach)).abs() <= 2.0 * tolerance,
        "{narrow} vs {}",
        big + reach
    );
}

/// C9: a cut right through a part leaves pieces, written together in the
/// part's one file with `RW-W302`, in every format.
#[test]
fn a_part_a_cut_splits_is_one_file_of_pieces() {
    let (_d, mut s) = kit_with("ev-split", split_ring);
    for format in [ExportFormat::Stl, ExportFormat::ThreeMf] {
        let o = run(&mut s, dry(format, &["ring_fwd"]));
        assert_eq!(o.files.len(), 1, "{format:?}");
        assert_eq!(o.solids.len(), 1, "{format:?}");
        assert_eq!(o.solids[0].parts, 2, "{format:?}");
        let m = message(&o, "RW-W302");
        assert!(m.starts_with("`ring_fwd` is 2 separate pieces"), "{m}");
        let hint = o
            .diagnostics
            .iter()
            .find(|d| d.code == "RW-W302")
            .and_then(|d| d.hint.as_deref())
            .unwrap();
        assert!(!hint.contains("merge"), "no merge here: {hint}");
        rests(&o.solids[0], [0.0; 2], "split");
    }
}

/// C10: cuts sealed inside a part are cavities: `RW-W304` from the
/// evaluated solid, for the part and for the whole rocket.
#[test]
fn cavities_a_cut_seals_are_warned() {
    let (_d, mut s) = kit_with("ev-sealed", sealed_vents);
    for format in [ExportFormat::Stl, ExportFormat::ThreeMf] {
        let o = run(&mut s, dry(format, &["ring_fwd"]));
        assert_eq!(o.solids[0].parts, 1);
        assert_eq!(o.solids[0].cuts, 3);
        let m = message(&o, "RW-W304");
        assert_eq!(m, "`ring_fwd` encloses 3 sealed cavities");
        // The holes are gone from the volume: the ring less three Ø18 x 2.
        let ring = PI * (47.0_f64.powi(2) - 19.0_f64.powi(2)) * 6.0;
        let holes = 3.0 * PI * 9.0_f64.powi(2) * 2.0;
        let v = o.solids[0].volume_mm3;
        assert!(((ring - holes) - v).abs() / (ring - holes) < 0.01, "{v}");
    }
    let whole = run(
        &mut s,
        ExportFileIn {
            format: ExportFormat::Stl,
            dry_run: true,
            ..ExportFileIn::default()
        },
    );
    assert_eq!(
        message(&whole, "RW-W304"),
        "`ring_fwd` encloses 3 sealed cavities"
    );
    // The kit's own vents go right through: no cavity.
    let (_d, mut s) = kit_with("ev-open", |t| t);
    let o = run(&mut s, dry(ExportFormat::Stl, &["ring_fwd"]));
    assert!(!codes(&o).contains(&"RW-W304"), "{:?}", o.diagnostics);
}

/// R2.5 for every part of the kit: each rests on the bed and is centred
/// within the tolerance, the uncut ones exactly where they were.
#[test]
fn every_kit_part_rests_on_the_bed() {
    let (_d, mut s) = kit_with("ev-kit", |t| t);
    let ids = [
        "nose",
        "body",
        "fins",
        "fins_airfoil",
        "bulkhead",
        "coupler",
        "mount",
        "ring_fwd",
        "ring_aft",
        "boattail",
        "lug",
        "button",
    ];
    for id in ids {
        let o = run(&mut s, dry(ExportFormat::Stl, &[id]));
        let tolerance = o.options.as_ref().unwrap().tolerance_mm;
        for solid in &o.solids {
            assert_eq!(solid.min_mm[2], 0.0, "{id}: {solid:?}");
            for a in 0..2 {
                let mid = 0.5 * (solid.min_mm[a] + solid.max_mm[a]);
                assert!(mid.abs() <= tolerance, "{id} axis {a}: {solid:?}");
            }
        }
    }
}

/// C6 with the STEP backend: the exact solid gets the mesh's corrected
/// placement.
#[cfg(feature = "step")]
#[test]
fn step_rests_a_trimmed_part_on_the_bed() {
    let (_d, mut s) = kit_with("ev-step-trim", |t| format!("{t}{TRIM}"));
    let o = run(&mut s, dry(ExportFormat::Step, &["bulkhead"]));
    rests(&o.solids[0], [0.0; 2], "step");
    assert!(
        (o.solids[0].size_mm[2] - 3.0).abs() <= 1.0e-6,
        "{:?}",
        o.solids[0]
    );
}

/// C9 with the STEP backend: the expected solid count is the evaluated
/// mesh's, so a part a cut splits is one file of two solids.
#[cfg(feature = "step")]
#[test]
fn step_writes_a_split_part_as_its_pieces() {
    let (_d, mut s) = kit_with("ev-step-split", split_ring);
    let o = run(&mut s, dry(ExportFormat::Step, &["ring_fwd"]));
    assert_eq!((o.files.len(), o.solids[0].parts), (1, 2));
    assert!(codes(&o).contains(&"RW-W302"), "{:?}", o.diagnostics);
    // The two rings left: 94/70 and 60/38, 6 long.
    let left =
        PI * (47.0_f64.powi(2) - 35.0_f64.powi(2) + 30.0_f64.powi(2) - 19.0_f64.powi(2)) * 6.0;
    assert!((o.solids[0].volume_mm3 - left).abs() / left < 1.0e-6);
}

/// C10 with the STEP backend: the expected shell count is the evaluated
/// mesh's, so cavities a cut seals pass the exact solid's check.
#[cfg(feature = "step")]
#[test]
fn step_counts_the_cavities_a_cut_seals() {
    let (_d, mut s) = kit_with("ev-step-sealed", sealed_vents);
    let o = run(&mut s, dry(ExportFormat::Step, &["ring_fwd"]));
    assert_eq!(
        message(&o, "RW-W304"),
        "`ring_fwd` encloses 3 sealed cavities"
    );
    let left = PI * (47.0_f64.powi(2) - 19.0_f64.powi(2)) * 6.0 - 3.0 * PI * 81.0 * 2.0;
    assert!((o.solids[0].volume_mm3 - left).abs() / left < 1.0e-6);
}
