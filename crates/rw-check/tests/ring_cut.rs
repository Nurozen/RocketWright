//! Clearance and cuts in a ring, bulkhead or engine block (D10). The overlap
//! rule compares the parts that sit in one tube. A cut that names a bulkhead
//! is the bulkhead's child, not the tube's, so a hole through the middle of a
//! bulkhead no longer reads as a part overlapping it.

mod common;

use rw_check::CheckReport;
use rw_model::{EvalOptions, SourceSet, eval, parse_source_with_warnings};

fn check(extra: &str) -> CheckReport {
    let text = format!(
        r#"
[c.nose]
type = "nose_cone"
shape = "ogive"
length = "150 mm"
od = "54 mm"
thickness = "2 mm"

[c.body]
type = "body_tube"
attach = {{ to = "nose.base" }}
length = "300 mm"
od = "54 mm"
id = "50 mm"

[c.plate]
type = "bulkhead"
attach = {{ to = "body.fore", at = "fore", offset = "100 mm" }}
length = "6 mm"

[c.mount]
type = "inner_tube"
attach = {{ to = "body.aft", at = "aft" }}
length = "100 mm"
od = "26 mm"
id = "24 mm"

[c.ring]
type = "centering_ring"
attach = {{ to = "mount.fore", at = "fore" }}
length = "6 mm"
id = "26 mm"
{extra}
"#
    );
    let (doc, warnings) = parse_source_with_warnings("rocket.rw.toml", &text).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    let mut set = SourceSet::default();
    set.docs.insert("rocket.rw.toml".to_string(), doc);
    let model = eval(&set, &EvalOptions::default());
    assert!(model.diagnostics.is_empty(), "{:#?}", model.diagnostics);
    common::run(&model)
}

/// `RW-E156` overlap and `RW-E157` protrusion findings, as `code path`.
fn fit_errors(r: &CheckReport) -> Vec<String> {
    r.diagnostics
        .iter()
        .filter(|d| d.code == "RW-E156" || d.code == "RW-E157")
        .map(|d| format!("{} {}", d.code, d.path.clone().unwrap_or_default()))
        .collect()
}

fn port(to: &str, cut: bool) -> String {
    format!(
        r#"
[c.port]
type = "bulkhead"
attach = {{ to = "{to}", at = "fore" }}
cut = {cut}
length = "6 mm"
od = "8 mm"
"#
    )
}

#[test]
fn the_base_model_fits() {
    assert_eq!(fit_errors(&check("")), Vec::<String>::new());
}

/// A hole on the axis of a bulkhead is the bulkhead's own cut: no overlap.
#[test]
fn a_concentric_cut_does_not_overlap_the_bulkhead_it_cuts() {
    let r = check(&port("plate.fore", true));
    assert_eq!(fit_errors(&r), Vec::<String>::new());
}

/// The same disc as a real part is the bulkhead's sibling in the tube and
/// does overlap it.
#[test]
fn the_same_part_without_cut_overlaps_the_bulkhead() {
    let r = check(&port("plate.fore", false));
    let got = fit_errors(&r);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].starts_with("RW-E156"), "{got:?}");
    let d = r.diagnostics.iter().find(|d| d.code == "RW-E156").unwrap();
    assert!(
        d.message.contains("port") && d.message.contains("plate"),
        "{}",
        d.message
    );
}

/// A concentric cut that names the tube is still an occupant of the tube and
/// overlaps the bulkhead it passes through; D10 changes nothing there.
#[test]
fn a_concentric_cut_in_the_tube_overlaps_as_before() {
    let r = check(
        r#"
[c.port]
type = "bulkhead"
attach = { to = "body.fore", at = "fore", offset = "100 mm" }
cut = true
length = "6 mm"
od = "8 mm"
"#,
    );
    let got = fit_errors(&r);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].starts_with("RW-E156"), "{got:?}");
}

/// Vent holes off the axis, repeated around a ring, raise nothing.
#[test]
fn off_axis_vents_in_a_ring_raise_nothing() {
    let r = check(
        r#"
[c.vents]
type = "bulkhead"
attach = { to = "ring.fore", at = "fore", radial = "19 mm" }
instances = { count = 3, pattern = "radial" }
cut = true
length = "6 mm"
od = "6 mm"
"#,
    );
    assert_eq!(fit_errors(&r), Vec::<String>::new());
}
