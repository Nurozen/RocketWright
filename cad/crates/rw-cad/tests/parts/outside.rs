//! Parts made with solids they did not make: a STEP file, another part, and the
//! outline of something in the rocket.

use std::rc::Rc;

use rw_cad::outside::{FromFile, Given, Solids, of_file, of_part};
use rw_cad::{Code, build_with, values};
use rw_part::worker::{
    ComponentShape, PROGRAM_VERSION, ProgramPoint, ProgramSeg, STAY, SketchStatus, SolidOp,
    SolidProgram,
};

use super::typed::component;
use super::*;

const PI: f64 = std::f64::consts::PI;

fn from(doc: &PartDoc, given: Given<'_>) -> Built {
    build_with(doc, &values::resolve(doc, &[]).unwrap(), given, &|| 0.0)
}

fn others<const N: usize>(list: [(&str, Solids); N]) -> Given<'static> {
    Given {
        others: list.map(|(id, s)| (id.to_owned(), s)).into(),
        ..Given::default()
    }
}

/// A peg of 8 mm along z with a head of 14 mm on it, at `x`.
fn peg(x: f64) -> PartDoc {
    doc(&[
        circles("f1", XY, &[[x, 20.0, 4.0]]),
        extrude("f2", "f1", "new_body", 30.0),
        circles("f3", XY, &[[x, 20.0, 7.0]]),
        extrude("f4", "f3", "add", 3.0),
    ])
}

const PEG: f64 = PI * (16.0 * 27.0 + 49.0 * 3.0);

fn step(doc: &PartDoc) -> String {
    sound(doc).step("Peg").unwrap()
}

fn file(doc: &PartDoc) -> FromFile {
    of_file(step(doc).as_bytes()).unwrap()
}

fn cut(id: &str, tool: &str, operation: &str) -> String {
    feature(
        id,
        "boolean",
        &format!(
            "operation = \"{operation}\"\ntarget = {{ body = \"f2\" }}\ntools = [{{ part = \"{tool}\" }}]"
        ),
    )
}

/// The exact names of the faces that begin with `start`.
fn faces(b: &Built, start: &str) -> Vec<String> {
    let all = b.names().faces.into_iter();
    let mut out: Vec<String> = all
        .filter(|f| f.exact && f.name.starts_with(start))
        .map(|f| f.name)
        .collect();
    out.sort();
    out
}

#[test]
fn a_file_is_read_as_solids_with_its_own_surfaces() {
    deep(|| {
        let read = file(&peg(30.0)).read;
        assert_eq!(read.bodies.len(), 1);
        assert_eq!(read.bodies[0].label, "Peg");
        close(read.volume, PEG);
        for (got, want) in [
            (read.min, [23.0, 13.0, 0.0]),
            (read.max, [37.0, 27.0, 30.0]),
        ] {
            assert!((0..3).all(|i| (got[i] - want[i]).abs() < 1e-6), "{got:?}");
        }
        let kinds: Vec<&str> = read.surfaces.keys().map(String::as_str).collect();
        assert_eq!(kinds, ["cylinder", "plane"]);
        assert!(read.notes.is_empty(), "{:?}", read.notes);

        // A file says what its numbers are in.
        let centimetres =
            step(&peg(30.0)).replace("SI_UNIT(.MILLI.,.METRE.)", "SI_UNIT(.CENTI.,.METRE.)");
        close(
            of_file(centimetres.as_bytes()).unwrap().read.volume,
            1000.0 * PEG,
        );

        // Every solid of a file counts, each by itself.
        let two = doc(&[
            circles("f1", XY, &[[0.0, 0.0, 5.0]]),
            extrude("f2", "f1", "new_body", 10.0),
            rect("f3", XY, [20.0, 0.0, 30.0, 10.0]),
            extrude("f4", "f3", "new_body", 4.0),
        ]);
        let read = file(&two).read;
        assert_eq!(read.bodies.len(), 2);
        close(read.volume, PI * 250.0 + 400.0);
        assert_eq!(read.bodies[1].name, "2");
    });
}

#[test]
fn what_is_no_solid_is_refused() {
    deep(|| {
        let said = |text: &str| match of_file(text.as_bytes()) {
            Ok(f) => panic!("{:?}", f.read),
            Err(e) => e.message,
        };
        assert!(said("solid peg\nendsolid peg\n").contains("STEP"));
        let whole = step(&peg(0.0));
        // One face less: what is left does not close.
        let shell = whole.find("CLOSED_SHELL('',(").unwrap() + "CLOSED_SHELL('',(".len();
        let first = whole[shell..].find(',').unwrap() + 1;
        let open = format!("{}{}", &whole[..shell], &whole[shell + first..]);
        let why = said(&open);
        println!("{why}");
        assert!(why.contains("`Peg` in the file"), "{why}");
    });
}

#[test]
fn a_file_cuts_a_part_and_its_faces_keep_their_names() {
    deep(|| {
        let given = |x: f64| others([("peg", Ok(file(&peg(x)).solids))]);
        let part = with(block(), [cut("f3", "peg", "subtract")]);
        let b = from(&part, given(30.0));
        all_ok(&b);
        // The head takes a step out of the block's lower side.
        let hole = PI * (49.0 * 3.0 + 16.0 * 7.0);
        close(volume(&b), BLOCK - hole);
        let round = faces(&b, "f3:peg/cylinder ");
        assert_eq!(round.len(), 2, "{round:?}");
        assert_eq!(b.bodies(), ["f2"]);
        assert_eq!(
            faces(&from(&part, given(30.0)), "f3:peg/"),
            faces(&b, "f3:peg/")
        );

        // A wall of it can be referred to, as long as it stays where it is.
        let top = (round.iter())
            .find(|r| {
                b.names()
                    .edges
                    .iter()
                    .any(|e| e.name == format!("f2:top|{r}"))
            })
            .unwrap();
        let broken = |x: f64| {
            let edges = format!("edges = [{{ edge = \"f2:top|{top}\" }}]\ndistance = \"1 mm\"");
            let doc = with(
                block(),
                [
                    cut("f3", "peg", "subtract"),
                    feature("f4", "chamfer", &edges),
                ],
            );
            from(&doc, given(x))
        };
        let b = broken(30.0);
        all_ok(&b);
        close(volume(&b), BLOCK - hole - PI * (4.0 + 1.0 / 3.0));
        assert_eq!(failure(&broken(25.0), "f4").code, Code::ReferenceLost);

        let on = with(block(), [cut("f3", "peg", "union")]);
        let b = from(&on, given(30.0));
        all_ok(&b);
        close(volume(&b), BLOCK + PI * 16.0 * 20.0);
    });
}

/// What `doc` is to the part that uses it.
fn used(id: &str, doc: &PartDoc) -> Solids {
    of_part(id, &make(doc)).map(Rc::new)
}

#[test]
fn another_part_is_a_tool_with_its_own_names() {
    deep(|| {
        let part = with(block(), [cut("f3", "peg", "subtract")]);
        let b = from(&part, others([("peg", used("peg", &peg(30.0)))]));
        all_ok(&b);
        close(volume(&b), BLOCK - PI * (49.0 * 3.0 + 16.0 * 7.0));
        let named = faces(&b, "f3:peg/");
        assert!(named.contains(&"f3:peg/f2:side:c1".to_owned()), "{named:?}");
        let words = b.label(&face_ref("f3:peg/f2:side:c1")).unwrap();
        assert_eq!(
            words,
            "round face of \"Feature f3\", from the part `peg`, diameter 8 mm"
        );
        // By its history: the wall is the same one when the peg is elsewhere.
        let moved = from(&part, others([("peg", used("peg", &peg(25.0)))]));
        assert!(faces(&moved, "f3:peg/").contains(&"f3:peg/f2:side:c1".to_owned()));

        // Not less of a part than was meant.
        let bad = with(
            block(),
            [feature(
                "f3",
                "fillet",
                "edges = [{ edge = \"f9:end|f9:start\" }]\nradius = \"1 mm\"",
            )],
        );
        let e = from(&part, others([("peg", used("peg", &bad))]));
        let e = failure(&e, "f3");
        assert_eq!(e.code, Code::Depends);
        assert!(
            e.message.contains("the part `peg` does not build: f3"),
            "{e:?}"
        );
        let e = from(&part, Given::default());
        assert_eq!(failure(&e, "f3").code, Code::ReferenceLost);
    });
}

#[test]
fn a_part_is_placed_in_another_as_a_body_of_its_own() {
    deep(|| {
        let given = || others([("peg", used("peg", &peg(30.0)))]);
        let place = |fields: &str| {
            let text = format!("bodies = [{{ part = \"peg\" }}]\n{fields}");
            with(block(), [feature("f3", "transform", &text)])
        };
        let up = place("z = \"50 mm\"");
        let b = from(&up, given());
        all_ok(&b);
        assert_eq!(b.bodies(), ["f2", "f3"]);
        close(volume(&b), BLOCK + PEG);
        let peg = &b.body_reports().unwrap()[1];
        assert!((peg.min[2] - 50.0).abs() < 1e-6 && (peg.max[2] - 80.0).abs() < 1e-6);
        assert!(faces(&b, "f3:peg/").contains(&"f3:peg/f2:side:c1".to_owned()));

        // Turned about an axis, and once more from where it lies itself.
        let turn =
            place("z = \"20 mm\"\nrotate = true\naxis = { axis = \"z\" }\nangle = \"90 deg\"");
        let b = from(&turn, given());
        all_ok(&b);
        let peg = &b.body_reports().unwrap()[1];
        assert!((peg.center[0] + 20.0).abs() < 1e-6 && (peg.center[1] - 30.0).abs() < 1e-6);
        let still = place("z = \"0 mm\"");
        let b = from(&still, given());
        assert_eq!(b.bodies(), ["f2", "f3"], "{:?}", b.status("f3"));
        close(volume(&b), BLOCK + PEG);

        // It is a body like any other from then on.
        let cut = with(
            block(),
            [
                feature(
                    "f3",
                    "transform",
                    "bodies = [{ part = \"peg\" }]\nz = \"-10 mm\"",
                ),
                feature(
                    "f4",
                    "boolean",
                    "operation = \"subtract\"\ntarget = { body = \"f2\" }\ntools = [{ body = \"f3\" }]",
                ),
            ],
        );
        let b = from(&cut, given());
        all_ok(&b);
        close(volume(&b), BLOCK - PI * 160.0);
    });
}

fn line(to: ProgramPoint) -> ProgramSeg {
    ProgramSeg::Line { to }
}

/// A fin of 3 mm across z = 0 with a rounded corner, a freeform edge as the
/// exporter samples one, and a hole.
fn fin() -> ComponentShape {
    let bend: Vec<ProgramPoint> = (0..=16)
        .map(|i| {
            let t = f64::from(i) / 16.0;
            [40.0 * (1.0 - t), 60.0 * (1.0 - t) - 12.0 * (PI * t).sin()]
        })
        .collect();
    let mut way = vec![0.0];
    for w in bend.windows(2) {
        let d = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
        way.push(way.last().unwrap() + d);
    }
    let segs = vec![
        line([100.0, 0.0]),
        line([90.0, 60.0]),
        line([40.0, 60.0]),
        ProgramSeg::Spline {
            fit: bend.iter().copied().step_by(2).collect(),
            params: way.iter().copied().step_by(2).collect(),
            check: bend.iter().copied().skip(1).step_by(2).collect(),
            check_params: way.iter().copied().skip(1).step_by(2).collect(),
            tol: 0.05,
            dev: 0.0,
            reversed: false,
        },
    ];
    component(
        "fins",
        SolidProgram {
            version: PROGRAM_VERSION,
            ops: vec![
                SolidOp::Mark {
                    node: "fins".into(),
                    component: None,
                },
                SolidOp::Wire {
                    frame: STAY,
                    start: [0.0, 0.0],
                    segs,
                },
                SolidOp::CircleWire {
                    frame: STAY,
                    center: [70.0, 30.0],
                    r: 8.0,
                },
                SolidOp::Face { holes: 1 },
                SolidOp::Prism {
                    dir: [0.0, 0.0, 3.0],
                },
            ],
        },
        &[STAY],
    )
}

/// A sketch drawn on `on` with nothing in it but the outline of the face `of`.
fn outline(id: &str, on: &str, of: &str) -> String {
    format!(
        "\n[[features]]\nid = \"{id}\"\nname = \"Outline\"\nkind = \"sketch\"\non = {on}\nentities = [\n  {{ id = \"j1\", type = \"projected\", from = {{ {of} }} }},\n]\n"
    )
}

/// A plate as thick as `depth` with the outline of the fin's side `face` drawn on
/// `on`.
fn traced(on: &str, face: &str, depth: f64) -> PartDoc {
    let of = format!("component = \"fins\", face = \"{face}\"");
    doc(&[
        outline("f1", on, &of),
        extrude("f2", "f1", "new_body", depth),
    ])
}

#[test]
fn a_face_of_the_part_is_drawn_into_a_sketch() {
    deep(|| {
        // A lid on the block's top, hole and all, and as wide as the block is.
        let lid = |width: f64| {
            let b = make(&doc(&[
                rect("f1", XY, [0.0, 0.0, width, 40.0]),
                extrude("f2", "f1", "new_body", 10.0),
                circles("f3", XY, &[[20.0, 20.0, 6.0]]),
                extrude("f4", "f3", "remove", 10.0),
                outline("f5", "{ face = \"f2:top\" }", "face = \"f2:top\""),
                extrude("f6", "f5", "new_body", 2.0),
            ]));
            all_ok(&b);
            assert_eq!(b.bodies(), ["f2", "f6"]);
            let lid = &b.body_reports().unwrap()[1];
            close(lid.volume, 2.0 * (width * 40.0 - PI * 36.0));
            assert!((lid.min[2] - 10.0).abs() < 1e-6, "{lid:?}");
        };
        lid(60.0);
        lid(55.0);
    });
}

#[test]
fn a_fin_s_whole_outline_is_drawn_into_a_sketch() {
    deep(|| {
        let fins = [fin()];
        let given = || Given::from(&fins[..]);
        let of_fin = rw_cad::typed::shape(&fins[0]).unwrap();
        let area = of_fin.bodies[0].volume / 3.0;
        for (on, face) in [
            (XY, "flat_a"),
            (XY, "flat_b"),
            ("{ plane = \"xy\" }\nflip = true", "flat_a"),
        ] {
            let b = from(&traced(on, face, 5.0), given());
            all_ok(&b);
            close(volume(&b), 5.0 * area);
            let body = &b.body_reports().unwrap()[0];
            // Where the fin is, on whichever side it is drawn.
            for i in 0..2 {
                let (got, want) = (body.center[i], of_fin.bodies[0].center[i]);
                assert!((got - want).abs() < 1e-5, "{on} {face}: {:?}", body.center);
            }
            let state = &b.sketches[0].state;
            assert_eq!((state.status, state.freedom), (SketchStatus::Full, 0));
            // Four lines or circles, and the spline in as many pieces as it has.
            assert!(state.drawn["j1"].len() > 4);
            // Its walls are numbered pieces, which nothing may refer to.
            assert!(faces(&b, "f2:side").is_empty());
            assert_eq!(faces(&b, "f2:"), ["f2:start", "f2:top"]);
        }
        let across = from(&traced("{ plane = \"xz\" }", "flat_a", 5.0), given());
        let e = failure(&across, "f1");
        assert_eq!(e.code, Code::Unsupported);
        assert!(e.message.contains("parallel"), "{e:?}");
        let edge_on = from(&traced(XY, "outline", 5.0), given());
        assert_eq!(failure(&edge_on, "f1").code, Code::ReferenceLost);
    });
}

/// Two noses OpenCascade wrote: faces of revolution that come to a point on
/// their axis (patch 0003 of the kernel). The volumes are worked out by hand.
#[test]
fn a_pointed_nose_from_another_program_is_read() {
    let thin =
        include_str!("../../../../../crates/rw-project/src/session/parts/tests/data/occ-nose.step");
    let with_shoulder = include_str!(
        "../../../../../crates/rw-project/src/session/parts/tests/data/occ-nose-with-shoulder.step"
    );
    deep(move || {
        for (file, volume, most) in [
            (thin, 10_198.978_9, 1e-6),
            (with_shoulder, 110_002.410_9, 1e-9),
        ] {
            let read = of_file(file.as_bytes()).unwrap().read;
            assert_eq!(read.bodies.len(), 1);
            assert!((read.volume / volume - 1.0).abs() < most, "{read:?}");
        }
    });
}
