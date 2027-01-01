//! Stored names: what they must survive, and what must make them fail.

use rw_cad::Code;

use super::*;

/// The block with a boss on top and a round on one of the boss's upright
/// edges. The round is `f9`, so that features can go in before it.
fn bossed(before: &[String], block_length: f64, edge: &str) -> PartDoc {
    let mut all = vec![
        rect("f1", XY, [0.0, 0.0, block_length, 40.0]),
        extrude("f2", "f1", "new_body", 10.0),
        rect("f3", XY, [10.0, 10.0, 30.0, 30.0]),
        extrude("f4", "f3", "add", 25.0),
    ];
    all.extend(before.iter().cloned());
    if !edge.is_empty() {
        let on = format!(
            "edges = [{{ edge = \"{edge}\", label = \"Upright corner\" }}]\nradius = \"2 mm\""
        );
        all.push(feature("f9", "fillet", &on));
    }
    doc(&all)
}

fn corner() -> String {
    edge(&sound(&bossed(&[], 60.0, "")), "f4:side:l1", "f4:side:l2")
}

/// What a 2 mm round on 15 mm of upright edge takes away.
const ROUND: f64 = (1.0 - std::f64::consts::FRAC_PI_4) * 4.0 * 15.0;
const BOSS: f64 = 400.0 * 15.0;

#[test]
fn references_survive_changes_that_keep_the_faces() {
    deep(|| {
        let e = corner();
        close(volume(&sound(&bossed(&[], 60.0, &e))), BLOCK + BOSS - ROUND);
        // A dimension.
        close(
            volume(&sound(&bossed(&[], 90.0, &e))),
            36_000.0 + BOSS - ROUND,
        );
        // A feature put in before it that does not touch the faces.
        let slot = [
            rect("f5", XY, [45.0, -1.0, 50.0, 41.0]),
            feature(
                "f6",
                "extrude",
                "profiles = { sketch = \"f5\", pick = \"material\" }\noperation = \"remove\"\nextent = \"through_all\"",
            ),
        ];
        let cut = sound(&bossed(&slot, 60.0, &e));
        close(volume(&cut), BLOCK + BOSS - ROUND - 2000.0);
        // The same feature suppressed again.
        let off = [
            slot[0].clone(),
            slot[1].replace("kind =", "suppressed = true\nkind ="),
        ];
        let b = make(&bossed(&off, 60.0, &e));
        assert_eq!(b.status("f6"), Some(&Status::Suppressed));
        assert_eq!(b.status("f9"), Some(&Status::Ok));
        close(volume(&b), BLOCK + BOSS - ROUND);
    });
}

fn holed(count: u32, refer: &str) -> PartDoc {
    let mut all = block();
    all.push(circles("f3", XY, &[[10.0, 10.0, 2.5]]));
    all.push(feature(
        "f4",
        "extrude",
        "profiles = { sketch = \"f3\", pick = \"material\" }\noperation = \"remove\"\nextent = \"through_all\"",
    ));
    all.push(feature(
        "f5",
        "linear_pattern",
        &format!(
            "features = [{{ feature = \"f4\" }}]\ndirection = {{ axis = \"x\" }}\ncount = 2\nspacing = \"15 mm\"\nsecond = true\nsecond_direction = {{ axis = \"y\" }}\nsecond_count = {count}\nsecond_spacing = \"10 mm\""
        ),
    ));
    if !refer.is_empty() {
        let on = format!("edges = [{{ edge = \"{refer}\" }}]\ndistance = \"0.5 mm\"");
        all.push(feature("f6", "chamfer", &on));
    }
    doc(&all)
}

/// The names of the bores, sorted.
fn bores(b: &Built) -> Vec<String> {
    let mut out: Vec<_> = b.names().faces.into_iter().map(|f| f.name).collect();
    out.retain(|n| n.starts_with("f4:side"));
    out.sort();
    out
}

#[test]
fn a_grown_pattern_names_its_copies_as_a_new_one_does() {
    deep(|| {
        let two = bores(&sound(&holed(2, "")));
        assert_eq!(
            two,
            [
                "f4:side:c1",
                "f4:side:c1@f5(0,1)",
                "f4:side:c1@f5(1,0)",
                "f4:side:c1@f5(1,1)"
            ]
        );
        let three = sound(&holed(3, ""));
        let names = bores(&three);
        assert_eq!(names.len(), 6);
        assert!(two.iter().all(|n| names.contains(n)), "{names:?}");
        // And they are the same holes: one step along x is 15 mm.
        for (name, x, y) in [
            ("f4:side:c1@f5(1,1)", 25.0, 20.0),
            ("f4:side:c1@f5(0,2)", 10.0, 30.0),
        ] {
            let at = |side: &str| {
                three
                    .measure(&face_ref(name), Some(&face_ref(side)))
                    .unwrap()
                    .distance
                    .unwrap()
            };
            close(at("f2:side:l4"), x - 2.5);
            close(at("f2:side:l1"), y - 2.5);
        }
    });
}

#[test]
fn a_reference_to_a_seed_survives_a_count_and_one_to_a_copy_does_not() {
    deep(|| {
        let base = sound(&holed(3, ""));
        let top = base
            .names()
            .faces
            .iter()
            .find(|f| f.label.ends_with("+Z"))
            .unwrap()
            .name
            .clone();
        let seed = edge(&base, "f4:side:c1", &top);
        for count in [1, 2, 3, 4] {
            let b = make(&holed(count, &seed));
            if count < 4 {
                all_ok(&b);
            } else {
                // The fourth row runs into the block's edge; the seed's
                // chamfer does not care.
                assert_eq!(b.status("f6"), Some(&Status::Ok));
            }
        }
        let copy = edge(&base, "f4:side:c1@f5(0,2)", &top);
        assert_eq!(sound(&holed(3, &copy)).status("f6"), Some(&Status::Ok));
        let b = make(&holed(2, &copy));
        let e = failure(&b, "f6");
        assert_eq!((e.code, e.lost.len()), (Code::ReferenceLost, 1));
        assert!(
            e.message.starts_with("reference lost, 1 missing"),
            "{}",
            e.message
        );
        close(volume(&b), BLOCK - 4.0 * std::f64::consts::PI * 62.5);
    });
}

#[test]
fn a_lost_reference_is_reported_and_the_rest_is_built() {
    deep(|| {
        let e = corner();
        let last = |d: PartDoc| {
            let mut d = d;
            let more = doc(&[
                circles("f20", XY, &[[50.0, 20.0, 3.0]]),
                extrude("f21", "f20", "add", 20.0),
            ]);
            d.features.extend(more.features);
            d
        };
        let pin = std::f64::consts::PI * 9.0 * 10.0;
        // The edge is taken away.
        let cut = [
            rect("f5", XY, [25.0, 5.0, 35.0, 35.0]),
            feature(
                "f6",
                "extrude",
                "profiles = { sketch = \"f5\", pick = \"material\" }\noperation = \"remove\"\nextent = \"through_all\"\nstart_offset = \"10 mm\"",
            ),
        ];
        let b = make(&last(bossed(&cut, 60.0, &e)));
        let fault = failure(&b, "f9");
        assert_eq!(fault.code, Code::ReferenceLost);
        assert!(
            fault.message.contains("` (Upright corner): "),
            "{}",
            fault.message
        );
        assert_eq!(fault.lost[0].label, "Upright corner");
        assert_eq!(fault.lost[0].kind, RefKind::Edge);
        // Offered instead: edges that are there, those of its faces first.
        let offered = &fault.lost[0].candidates;
        assert!(!offered.is_empty() && offered.len() <= 3);
        assert!(offered[0].name.contains("f4:side:l"), "{offered:?}");
        let edges = b.names().edges;
        for c in offered {
            let there = edges.iter().find(|e| e.name == c.name).unwrap();
            assert!(there.exact && there.label == c.label, "{c:?}");
        }
        assert_eq!(b.status("f21"), Some(&Status::Ok));
        close(volume(&b), BLOCK + BOSS * 0.75 + pin);
        // The sketch is drawn again with other lines.
        let mut d = last(bossed(&[], 60.0, &e));
        let mut again = doc(&[rect("f3", XY, [10.0, 10.0, 30.0, 30.0])
            .replace("\"l1", "\"m1")
            .replace("\"l2", "\"m2")
            .replace("\"l3", "\"m3")
            .replace("\"l4", "\"m4")]);
        d.features[2] = again.features.remove(0);
        let b = make(&d);
        assert_eq!(failure(&b, "f9").code, Code::ReferenceLost);
        close(volume(&b), BLOCK + BOSS + pin);
        // The feature that made it is suppressed.
        let mut d = last(bossed(&[], 60.0, &e));
        d.features[3].suppressed = true;
        let b = make(&d);
        assert_eq!(failure(&b, "f9").code, Code::ReferenceLost);
        close(volume(&b), BLOCK + pin);
    });
}

/// A slot across the block, `x` from one end, that cuts it to `deep` mm.
fn slotted(x: f64, refer: &str) -> PartDoc {
    let mut all = block();
    all.push(rect("f3", XY, [x, -1.0, x + 10.0, 41.0]));
    all.push(feature(
        "f4",
        "extrude",
        "profiles = { sketch = \"f3\", pick = \"material\" }\noperation = \"remove\"\nextent = \"through_all\"\nstart_offset = \"4 mm\"",
    ));
    if !refer.is_empty() {
        let on = format!("edges = [{{ edge = \"{refer}\" }}]\nradius = \"1 mm\"");
        all.push(feature("f5", "fillet", &on));
    }
    doc(&all)
}

/// The end of the block at `x`, where nothing else of the part reaches.
fn front_edge_of_piece(b: &Built, near: &str) -> Option<String> {
    let all = b.names().edges;
    let front: Vec<_> = (all.iter())
        .filter(|e| e.exact && e.label.contains("facing +Z") && e.name.contains("f2:side:l1"))
        .collect();
    front
        .iter()
        .find(|e| {
            let d = b.measure(
                &Reference::new(RefKind::Edge, &e.name),
                Some(&face_ref(near)),
            );
            d.unwrap().distance.unwrap() < 1e-6
        })
        .map(|e| e.name.clone())
}

#[test]
fn the_pieces_of_a_split_face_keep_their_names_or_refuse() {
    deep(|| {
        // The slot cuts the top in a 10 and a 40 mm piece, then in a 40 and a
        // 10 mm one: whichever goes by size swaps them.
        let first = sound(&slotted(10.0, ""));
        let Some(name) = front_edge_of_piece(&first, "f2:side:l4") else {
            panic!("{:#?}", first.names().edges);
        };
        for x in [10.0, 25.0, 40.0] {
            let b = make(&slotted(x, &name));
            match b.status("f5") {
                Some(Status::Ok) => {
                    // The round is x long: it is on the piece at the near end.
                    let took = BLOCK - 10.0 * 40.0 * 6.0 - volume(&b);
                    close(took, (1.0 - std::f64::consts::FRAC_PI_4) * x);
                }
                Some(Status::Failed(e)) => assert_eq!(e.code, Code::ReferenceLost),
                other => panic!("{other:?}"),
            }
        }
        assert_eq!(make(&slotted(40.0, &name)).status("f5"), Some(&Status::Ok));
        // An edge that was whole is refused once it is in two pieces.
        let whole = sound(&doc(&block()));
        let top = whole
            .names()
            .faces
            .iter()
            .find(|f| f.label.ends_with("+Z"))
            .unwrap()
            .name
            .clone();
        let long = edge(&whole, "f2:side:l1", &top);
        assert_eq!(
            failure(&make(&slotted(25.0, &long)), "f5").code,
            Code::ReferenceLost
        );
    });
}

/// A slot right through the block, leaving two bodies.
fn parted(x: f64) -> PartDoc {
    with(
        block(),
        [
            rect("f3", XY, [x, -1.0, x + 10.0, 41.0]),
            feature(
                "f4",
                "extrude",
                "profiles = { sketch = \"f3\", pick = \"material\" }\noperation = \"remove\"\nextent = \"through_all\"",
            ),
        ],
    )
}

#[test]
fn the_record_keeps_the_names_of_bodies() {
    deep(|| {
        let first = sound(&parted(10.0));
        let of = |b: &Built, name: &str| {
            let all = b.body_reports().unwrap();
            all.iter().find(|r| r.name == name).unwrap().clone()
        };
        let mut names = first.bodies();
        names.sort();
        assert_eq!(names, ["f2", "f4"]);
        let record = first.records["f4"].clone();
        let left = if of(&first, "f2").min[0] < 1.0 {
            "f2"
        } else {
            "f4"
        };
        // The other piece is now the larger one.
        let mut d = parted(40.0);
        d.feature_mut("f4").unwrap().record = Some(record.clone());
        let second = sound(&d);
        assert!(of(&second, left).min[0].abs() < 1e-6);
        assert_eq!(second.records["f4"], record);
        assert!(second.warnings.is_empty(), "{:?}", second.warnings);
        // A record of another version is not read, and nothing breaks.
        let mut other = record;
        other.insert("v".to_owned(), 99.into());
        d.feature_mut("f4").unwrap().record = Some(other);
        assert_eq!(sound(&d).bodies().len(), 2);
    });
}

#[test]
fn a_mate_frame_follows_its_face() {
    deep(|| {
        let at = |length: f64| {
            let mut all = vec![
                rect("f1", XY, [0.0, 0.0, length, 40.0]),
                extrude("f2", "f1", "new_body", 10.0),
            ];
            all.push(feature(
                "f3",
                "mate_frame",
                "origin = { face = \"f2:side:l2\" }",
            ));
            sound(&doc(&all)).frames()["f3"]
        };
        for length in [60.0, 95.0] {
            let f = at(length);
            for (got, want) in f.origin.into_iter().zip([length, 20.0, 5.0]) {
                close(got, want);
            }
            assert_eq!(f.z, [1.0, 0.0, 0.0]);
        }
    });
}

#[test]
fn a_reference_into_a_round_finds_it_again() {
    deep(|| {
        let e = corner();
        let round = format!("f9:round({e})");
        let refer = |length: f64| {
            let mut d = bossed(&[], length, &e);
            d.features.extend(
                doc(&[feature(
                    "f10",
                    "axis",
                    &format!("by = \"round_face\"\nface = {{ face = \"{round}\" }}"),
                )])
                .features,
            );
            d
        };
        for length in [60.0, 90.0] {
            let b = sound(&refer(length));
            let (p, along) = b.axes()["f10"];
            assert_eq!(along, [0.0, 0.0, 1.0]);
            close(p[0], 28.0);
            close(p[1], 12.0);
        }
        let mut d = refer(60.0);
        d.features[4].suppressed = true;
        assert_eq!(failure(&make(&d), "f10").code, Code::ReferenceLost);
    });
}

#[test]
fn every_exact_name_finds_its_own_thing_and_labels_are_words() {
    deep(|| {
        let b = sound(&bossed(&[], 60.0, &corner()));
        let n = b.names();
        for (kind, list) in [
            (RefKind::Face, &n.faces),
            (RefKind::Edge, &n.edges),
            (RefKind::Vertex, &n.vertices),
        ] {
            for l in list {
                assert!(l.exact, "{} is not exact", l.name);
                assert!(
                    !l.label.is_empty() && !l.label.contains("F4"),
                    "{}",
                    l.label
                );
                let r = Reference::new(kind, &l.name);
                assert!(b.measure(&r, None).is_ok(), "{}", l.name);
                assert_eq!(b.label(&r).as_deref(), Some(l.label.as_str()));
            }
        }
        // A cube has 6, 12 and 8; the boss adds 5, 12 and 8; the round 1, 3
        // and 2.
        assert_eq!(
            (n.faces.len(), n.edges.len(), n.vertices.len()),
            (12, 27, 18)
        );
    });
}

// ---- several bodies ---------------------------------------------------------------

/// Rectangles and circles in one sketch `f1`, each with the number its first line
/// or its circle has; the third number of a circle is its radius.
fn outlines(rects: &[(u32, [f64; 4])], round: &[(u32, [f64; 3])]) -> String {
    let mut out = format!(
        "\n[[features]]\nid = \"f1\"\nname = \"Outlines\"\nkind = \"sketch\"\non = {XY}\nentities = [\n"
    );
    for (n, [x0, y0, x1, y1]) in rects {
        for (i, [x, y]) in [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].iter().enumerate() {
            let k = *n as usize + i;
            out += &format!("  {{ id = \"p{k}\", type = \"point\", at = [{x:?}, {y:?}] }},\n");
        }
        for i in 0..4 {
            let (k, next) = (n + i, n + (i + 1) % 4);
            out += &format!(
                "  {{ id = \"l{k}\", type = \"line\", start = \"p{k}\", end = \"p{next}\" }},\n"
            );
        }
    }
    for (n, [x, y, r]) in round {
        out += &format!(
            "  {{ id = \"p{n}\", type = \"point\", at = [{x:?}, {y:?}] }},\n  {{ id = \"c{n}\", type = \"circle\", center = \"p{n}\", radius = {r:?} }},\n"
        );
    }
    out + "]\n"
}

const FIRST: (u32, [f64; 4]) = (6, [0.0, 0.0, 10.0, 10.0]);
const SECOND: (u32, [f64; 4]) = (16, [20.0, 0.0, 35.0, 10.0]);

/// The volume of a body, and how low it reaches.
fn weigh(b: &Built, name: &str) -> (f64, f64) {
    let all = b.body_reports().unwrap();
    let it = all.iter().find(|r| r.name == name).unwrap();
    (it.volume, it.min[2])
}

#[test]
fn a_second_outline_leaves_the_first_body_its_name() {
    deep(|| {
        let of = |sketch: String| {
            sound(&doc(&[
                sketch,
                extrude("f10", "f1", "new_body", 10.0),
                feature(
                    "f12",
                    "transform",
                    "bodies = [{ body = \"f10\" }]\nz = \"50 mm\"",
                ),
            ]))
        };
        for (b, other) in [
            (of(outlines(&[FIRST, SECOND], &[])), 1500.0),
            (
                of(outlines(&[FIRST], &[(16, [30.0, 5.0, 4.0])])),
                std::f64::consts::PI * 160.0,
            ),
        ] {
            let (lifted, new) = (weigh(&b, "f10"), weigh(&b, "f10.2"));
            close(lifted.0, 1000.0);
            assert!((lifted.1 - 50.0).abs() < 1e-6, "{lifted:?}");
            close(new.0, other);
            assert!(new.1.abs() < 1e-6, "{new:?}");
        }
    });
}

#[test]
fn a_face_is_found_again_when_another_body_has_one_like_it() {
    deep(|| {
        let of = |sketch: String, more: Vec<String>| {
            let mut all = vec![sketch, extrude("f10", "f1", "new_body", 10.0)];
            all.extend(more);
            sound(&doc(&all))
        };
        let one = || outlines(&[FIRST], &[]);
        let two = || outlines(&[FIRST, SECOND], &[]);
        let exact = |b: &Built| {
            let n = b.names();
            for x in n.faces.iter().chain(&n.edges).chain(&n.vertices) {
                assert!(x.exact, "{}", x.name);
            }
            n
        };
        exact(&of(two(), Vec::new()));
        // What refers to the first body by a face, an edge and a corner, and a
        // round it has, each found by the name it has in `names`.
        let used = |names: &Built| {
            let n = exact(names);
            let on = |all: &[Listed], of: &[&str]| {
                let has = |x: &&Listed| {
                    x.body == "f10"
                        && x.name.split('|').count() == of.len()
                        && of.iter().all(|f| x.name.contains(f))
                };
                all.iter().find(has).unwrap().name.clone()
            };
            let top = on(&n.faces, &["f10:top"]);
            let rim = on(&n.edges, &["f10:side:l6", "f10:top"]);
            let corner = on(&n.vertices, &["f10:side:l7", "f10:side:l8", "f10:top"]);
            vec![
                feature(
                    "f20",
                    "point",
                    &format!("from = {{ vertex = \"{corner}\" }}"),
                ),
                feature(
                    "f21",
                    "mate_frame",
                    &format!("origin = {{ face = \"{top}\" }}"),
                ),
                feature(
                    "f22",
                    "fillet",
                    &format!("edges = [{{ edge = \"{rim}\" }}]\nradius = \"2 mm\""),
                ),
            ]
        };
        let (alone, both) = (of(one(), Vec::new()), of(two(), Vec::new()));
        for from in [&alone, &both] {
            let more = used(from);
            for sketch in [one(), two()] {
                let b = of(sketch, more.clone());
                close(
                    weigh(&b, "f10").0,
                    1000.0 - 10.0 * (4.0 - std::f64::consts::PI),
                );
                let n = exact(&b);
                // The round is found again as well.
                let round = n.faces.iter().find(|f| f.name.starts_with("f22:round"));
                let round = round.unwrap().name.clone();
                for sketch in [one(), two()] {
                    let mut again = more.clone();
                    again.push(feature(
                        "f23",
                        "plane",
                        &format!("base = {{ face = \"{round}\" }}\noffset = \"0 mm\""),
                    ));
                    let all = [vec![sketch, extrude("f10", "f1", "new_body", 10.0)], again];
                    let b = make(&doc(&all.concat()));
                    // It is found: what is wrong with it is that it is round.
                    let why = failure(&b, "f23");
                    assert!(why.to_string().contains("not flat"), "{why:?}");
                }
            }
        }
    });
}

#[test]
fn a_plug_that_is_kept_keeps_its_faces() {
    deep(|| {
        let of = |before: &[String], wall: &str| {
            let mut all = block();
            all.push(rect("f3", XY, [10.0, 10.0, 20.0, 20.0]));
            all.push(extrude("f4", "f3", "new_body", 30.0));
            all.extend(before.iter().cloned());
            all.push(feature(
                "f9",
                "mate_frame",
                &format!("origin = {{ face = \"{wall}\" }}"),
            ));
            make(&doc(&all))
        };
        let cut = [feature(
            "f5",
            "boolean",
            "operation = \"subtract\"\ntarget = { body = \"f2\" }\ntools = [{ body = \"f4\" }]\nkeep_tools = true",
        )];
        let (free, held) = (of(&[], "f4:side:l2"), of(&cut, "f4:side:l2"));
        for b in [&free, &held] {
            all_ok(b);
            // The plug's wall faces out, the hole's the other way.
            assert!((b.frames()["f9"].z[0] - 1.0).abs() < 1e-9);
        }
        for (wall, way) in [("f4:side:l2&f4", 1.0), ("f4:side:l2&f2", -1.0)] {
            let b = of(&cut, wall);
            all_ok(&b);
            assert!((b.frames()["f9"].z[0] - way).abs() < 1e-9, "{wall}");
        }
        // Cut in two, neither half is the face that was there.
        let halves = [
            feature(
                "f5",
                "plane",
                "base = { plane = \"yz\" }\noffset = \"15 mm\"",
            ),
            feature(
                "f6",
                "split",
                "body = { body = \"f4\" }\nplane = { plane = \"f5\" }",
            ),
        ];
        let b = of(&halves, "f4:side:l1");
        assert_eq!(failure(&b, "f9").code, Code::ReferenceLost);
    });
}

// ---- what a name says stays true -----------------------------------------------------

fn middle_of(b: &Built, face: &str) -> [f64; 3] {
    let all = b.named().unwrap();
    let it = all.iter().find(|n| n.name == face);
    it.unwrap_or_else(|| panic!("no {face}")).at.unwrap()
}

/// A quarter of a ring: a rectangle turned about the x axis.
fn bent(y: [f64; 2], more: &str) -> Vec<String> {
    vec![
        rect("f1", XY, [0.0, y[0], 10.0, y[1]]),
        feature(
            "f2",
            "revolve",
            &format!(
                "profiles = {{ sketch = \"f1\", pick = \"material\" }}\naxis = {{ axis = \"x\" }}\nangle = \"90 deg\"\n{more}"
            ),
        ),
    ]
}

#[test]
fn a_turn_starts_at_its_sketch_whichever_way_it_goes() {
    deep(|| {
        for y in [[10.0, 20.0], [-20.0, -10.0]] {
            for flip in [false, true] {
                let b = sound(&doc(&bent(
                    y,
                    &format!("extent = \"partial\"\nflip = {flip}"),
                )));
                let [_, at, height] = middle_of(&b, "f2:start");
                assert!(height.abs() < 1e-3, "{y:?} {flip}: {height}");
                // Forward about x is from y to z.
                let way = if flip { -at } else { at };
                let [_, at, height] = middle_of(&b, "f2:end");
                assert!(at.abs() < 1e-3 && height * way > 0.0, "{y:?} {flip}");
            }
            // Half of it lies on either side, and the start is the one behind.
            let b = sound(&doc(&bent(y, "extent = \"symmetric\"")));
            let [_, at, height] = middle_of(&b, "f2:start");
            assert!((at + height).abs() < 1e-3, "{y:?}: {at} {height}");
            let [_, at, height] = middle_of(&b, "f2:end");
            assert!((at - height).abs() < 1e-3, "{y:?}: {at} {height}");
        }
    });
}

#[test]
fn a_round_is_named_after_its_edge_whatever_its_size() {
    deep(|| {
        let of = |kind: &str, size: f64, more: &[String]| {
            let field = if kind == "chamfer" {
                "distance"
            } else {
                "radius"
            };
            let mut all = bent([10.0, 20.0], "extent = \"partial\"");
            all.push(feature(
                "f3",
                kind,
                &format!("edges = [{{ face = \"f2:start\" }}]\n{field} = \"{size} mm\""),
            ));
            all.extend(more.iter().cloned());
            sound(&doc(&all))
        };
        for kind in ["chamfer", "fillet"] {
            for size in [0.2, 0.4, 0.6, 1.0, 2.0] {
                let b = of(kind, size, &[]);
                let faces = b.names().faces;
                for (line, axis, side) in [
                    ("l1", 1, 10.0),
                    ("l2", 0, 10.0),
                    ("l3", 1, 20.0),
                    ("l4", 0, 0.0),
                ] {
                    let name = format!("f3:round(f2:side:{line}|f2:start)");
                    let all: Vec<_> = faces.iter().map(|f| &f.name).collect();
                    assert!(faces.iter().any(|f| f.name == name && f.exact), "{all:?}");
                    // And it is the one beside that line.
                    let at = middle_of(&b, &name)[axis];
                    assert!((at - side).abs() < size, "{kind} {size} {name}: {at}");
                }
            }
        }
        // So what is drawn on one stays there.
        let on = [feature(
            "f4",
            "plane",
            "base = { face = \"f3:round(f2:side:l2|f2:start)\" }\noffset = \"0 mm\"",
        )];
        for size in [0.5, 1.0] {
            of("chamfer", size, &on);
        }
        // A copy carries the kernel's name on, so nothing may be drawn on one.
        let again = [feature(
            "f5",
            "linear_pattern",
            "features = [{ feature = \"f2\" }, { feature = \"f3\" }]\ndirection = { axis = \"x\" }\ncount = 2\nspacing = \"20 mm\"",
        )];
        let b = of("chamfer", 1.0, &again);
        for f in b.names().faces {
            let copy = f.name.contains("round(") && f.name.contains("f5");
            assert!(!(copy && f.exact), "{}", f.name);
        }
    });
}

#[test]
fn a_direction_from_an_edge_does_not_turn_round() {
    deep(|| {
        let of = |top: f64, record: Option<&serde_json::Map<String, serde_json::Value>>| {
            let plate = format!(
                "\n[[features]]\nid = \"f1\"\nname = \"Plate\"\nkind = \"sketch\"\non = {XY}\nentities = [\n  {{ id = \"p1\", type = \"point\", at = [0, 0] }},\n  {{ id = \"p2\", type = \"point\", at = [40, 0] }},\n  {{ id = \"p3\", type = \"point\", at = [{top:?}, 40] }},\n  {{ id = \"p4\", type = \"point\", at = [0, 40] }},\n  {{ id = \"l1\", type = \"line\", start = \"p1\", end = \"p2\" }},\n  {{ id = \"l2\", type = \"line\", start = \"p2\", end = \"p3\" }},\n  {{ id = \"l3\", type = \"line\", start = \"p3\", end = \"p4\" }},\n  {{ id = \"l4\", type = \"line\", start = \"p4\", end = \"p1\" }},\n]\n"
            );
            let mut d = doc(&[
                plate,
                extrude("f2", "f1", "new_body", 5.0),
                circles("f3", XY, &[[20.0, 20.0, 2.0]]),
                feature(
                    "f4",
                    "extrude",
                    "profiles = { sketch = \"f3\", pick = \"material\" }\noperation = \"remove\"\nextent = \"through_all\"",
                ),
                feature(
                    "f5",
                    "linear_pattern",
                    "features = [{ feature = \"f4\" }]\ndirection = { edge = \"f2:side:l2|f2:top\" }\ncount = 2\nspacing = \"10 mm\"",
                ),
            ]);
            d.feature_mut("f5").unwrap().record = record.cloned();
            sound(&d)
        };
        let first = of(41.0, None);
        let copy = "f4:side:c1@f5(1)";
        assert!(middle_of(&first, copy)[1] > 29.0);
        let second = of(39.0, Some(&first.records["f5"]));
        assert!(middle_of(&second, copy)[1] > 29.0, "{:?}", second.records);
        // It follows the edge on, and nothing else is written down.
        let third = of(20.0, Some(&second.records["f5"]));
        assert!(middle_of(&third, copy)[1] > 28.0);
        assert_eq!(second.records.len(), 1);
        assert_eq!(
            of(39.0, Some(&second.records["f5"])).records,
            second.records
        );
    });
}
