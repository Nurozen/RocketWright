//! The worker program as a session drives it: started, greeted, asked, ended.
//! How a session copes with one that misbehaves is tested without a kernel, in
//! `crates/rw-project/tests/cad_worker.rs`.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

#[path = "../../../identity.rs"]
mod identity;

use std::collections::BTreeMap;
use std::io::Read;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::Instant;

use rw_part::document::RefKind;
use rw_part::mesh::MeshFile;
use rw_part::worker::frame::{FrameLimits, read_frame, write_frame};
use rw_part::worker::{
    ApplySketchTool, BodyFile, BuildPart, BuildShape, CadError, CadErrorCode, Call, CheckPlate,
    CheckSolids, ComponentShape, ComponentSolid, ExportPart, ExportSolids, FeatureStatus, Hello,
    HelloReply, MadeWith, MeasurePart, Meets, OutlineFace, Output, PROBE_CUBE_MM, PartBuilt,
    PartFormat, PartSource, PickPart, PlacedSolid, Progress, ReadBody, Reply, ReplyBody, Request,
    STAY, SketchDrag, SketchSolved, SketchStatus, SolidAnswer, SolidAsk, SolidScene, SolidSource,
    SolveSketch, Step, Target,
};
use serde_json::{Value, json};

struct Worker {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: ChildStdout,
    /// What it said it was at while it worked on the last request.
    steps: Vec<Step>,
}

impl Worker {
    fn start() -> Self {
        let own = env!("CARGO_BIN_EXE_rw-cad-worker").into();
        let mut child = Command::new(std::env::var_os("RW_CAD_WORKER").unwrap_or(own))
            .arg("batch")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Self {
            stdin: child.stdin.take(),
            stdout: child.stdout.take().unwrap(),
            child,
            steps: Vec::new(),
        }
    }

    fn greet(&mut self, pin: String) -> HelloReply {
        let limits = FrameLimits::default();
        write_frame(self.stdin.as_mut().unwrap(), &Hello::new(pin), &[], &limits).unwrap();
        read_frame(&mut self.stdout, &limits).unwrap().unwrap().0
    }

    fn ask(&mut self, id: u64, call: Call) -> Output {
        self.try_ask(id, call).unwrap_or_else(|e| panic!("{e}")).0
    }

    fn try_ask(&mut self, id: u64, call: Call) -> Result<(Output, Vec<u8>), CadError> {
        self.send(id, call, &[])
    }

    fn send(&mut self, id: u64, call: Call, payload: &[u8]) -> Result<(Output, Vec<u8>), CadError> {
        let limits = FrameLimits::default();
        let request = Request { id, call };
        write_frame(self.stdin.as_mut().unwrap(), &request, payload, &limits).unwrap();
        self.steps.clear();
        let (reply, payload) = loop {
            let (message, payload) = read_frame::<Value>(&mut self.stdout, &limits)
                .unwrap()
                .unwrap();
            match Progress::of(&message.to_string()) {
                Some(p) => self.steps.push(p.unwrap().step),
                None => break (serde_json::from_value::<Reply>(message).unwrap(), payload),
            }
        };
        assert_eq!(reply.id, id);
        match reply.body {
            ReplyBody::Result(output) => Ok((output, payload)),
            ReplyBody::Error(e) => Err(e),
        }
    }

    /// Waits for a clean exit with nothing more on stdout.
    fn ends(mut self) {
        let mut rest = Vec::new();
        self.stdout.read_to_end(&mut rest).unwrap();
        assert!(rest.is_empty(), "{rest:?}");
        assert!(self.child.wait().unwrap().success());
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What `rw-project`'s build script makes of the same files: the worker has to
/// say the same of itself, or no session takes it.
fn pin() -> String {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../..");
    identity::Identity::read(std::path::Path::new(root))
        .unwrap()
        .name()
}

#[test]
fn a_session_can_use_the_kernel() {
    let mut worker = Worker::start();
    let greeting = worker.greet(pin());
    assert_eq!(greeting, HelloReply::Hello(Hello::new(pin())));
    let pid = worker.child.id();
    assert_eq!(worker.ask(1, Call::Ping), Output::Pong { pid });
    let Output::KernelInfo(info) = worker.ask(2, Call::KernelInfo) else {
        panic!("not a kernel_info answer");
    };
    assert_eq!(
        pin().split_once('@').unwrap().0,
        format!("v{}", info.solidcraft)
    );
    assert!(!info.solidcore.is_empty());
    let exact = PROBE_CUBE_MM.powi(3);
    assert!((info.cube_mm3 - exact).abs() <= 1e-6 * exact, "{info:?}");
    assert_eq!(worker.ask(3, Call::Shutdown), Output::Done);
    worker.ends();
}

#[test]
fn another_pin_is_refused() {
    let mut worker = Worker::start();
    match worker.greet("v0.0.0@another".into()) {
        HelloReply::Refused(e) => assert_eq!(e.code, CadErrorCode::PinMismatch),
        other => panic!("{other:?}"),
    }
    worker.ends();
}

#[test]
fn it_ends_when_its_pipe_closes() {
    let mut worker = Worker::start();
    worker.greet(pin());
    worker.stdin = None;
    worker.ends();
}

/// A block, a cut that leaves two bodies and a round on an edge that is not
/// there.
const PARTED: &str = r#"format = 1
name = "Parted"

[[features]]
id = "f1"
name = "Outline"
kind = "sketch"
on = { plane = "xy" }
entities = [
  { id = "p1", type = "point", at = [0, 0] },
  { id = "p2", type = "point", at = [60, 0] },
  { id = "p3", type = "point", at = [60, 40] },
  { id = "p4", type = "point", at = [0, 40] },
  { id = "l1", type = "line", start = "p1", end = "p2" },
  { id = "l2", type = "line", start = "p2", end = "p3" },
  { id = "l3", type = "line", start = "p3", end = "p4" },
  { id = "l4", type = "line", start = "p4", end = "p1" },
]

[[features]]
id = "f2"
name = "Block"
kind = "extrude"
profiles = { sketch = "f1", pick = "regions", regions = [{ outer = ["l1", "l2", "l3", "l4"] }] }
distance = "10 mm"

[[features]]
id = "f3"
name = "Cut line"
kind = "sketch"
on = { plane = "xy" }
entities = [
  { id = "p1", type = "point", at = [10, -1] },
  { id = "p2", type = "point", at = [20, -1] },
  { id = "p3", type = "point", at = [20, 41] },
  { id = "p4", type = "point", at = [10, 41] },
  { id = "l1", type = "line", start = "p1", end = "p2" },
  { id = "l2", type = "line", start = "p2", end = "p3" },
  { id = "l3", type = "line", start = "p3", end = "p4" },
  { id = "l4", type = "line", start = "p4", end = "p1" },
]

[[features]]
id = "f4"
name = "Cut in two"
kind = "extrude"
profiles = { sketch = "f3", pick = "material" }
operation = "remove"
extent = "through_all"

[[features]]
id = "f5"
name = "Round"
kind = "fillet"
edges = [{ edge = "f2:side:l1|f2:side:l9", label = "Front corner" }]
radius = "1 mm"

[[features]]
id = "f6"
name = "Mount"
kind = "mate_frame"
origin = { face = "f2:side:l2" }
"#;

/// The document as a session sends it: every number of `PARTED` but these two
/// is left at its default, which is zero.
fn request(document: &str) -> Call {
    Call::BuildPart(Box::new(part(document)))
}

fn part(document: &str) -> BuildPart {
    let doc = rw_part::document::parse("parts/parted.part.toml", document);
    let mut values: BTreeMap<String, f64> = (doc.iter())
        .flat_map(|d| d.values())
        .map(|(at, ..)| (at, 0.0))
        .collect();
    values.insert("/features/1/distance".into(), 10.0);
    values.insert("/features/4/radius".into(), 1.0);
    BuildPart {
        key: "k".into(),
        part: PartSource {
            id: "parted".into(),
            document: document.into(),
            values,
        },
        uses: MadeWith::default(),
    }
}

fn built((output, payload): (Output, Vec<u8>)) -> (PartBuilt, Vec<u8>) {
    match output {
        Output::PartBuilt(b) => (*b, payload),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_part_is_built_and_what_failed_is_reported() {
    let mut worker = Worker::start();
    worker.greet(pin());
    let (part, files) = built(worker.try_ask(1, request(PARTED)).unwrap());
    // Each feature is named before it is built, and each body before its mesh.
    let feature = |id: &str| Step::Feature {
        part: "parted".into(),
        id: id.into(),
    };
    let meshes = (part.meshes.iter()).map(|m| Step::Mesh {
        body: m.body.clone(),
    });
    let mut steps: Vec<_> = ["f1", "f2", "f3", "f4", "f5", "f6"].map(feature).into();
    steps.push(Step::Rest);
    steps.extend(meshes);
    steps.push(Step::Rest);
    assert_eq!(worker.steps, steps);
    // The cut takes 10 of 60 mm.
    assert_eq!(part.summary.bodies, 2, "{:?}", part.features);
    assert!((part.summary.volume - 20_000.0).abs() < 1e-6, "{part:?}");
    assert_eq!(part.summary.max, [60.0, 40.0, 10.0]);
    let status: Vec<_> = part
        .features
        .iter()
        .map(|f| (f.id.as_str(), f.status))
        .collect();
    use FeatureStatus::{Failed, Ok};
    assert_eq!(
        status,
        [
            ("f1", Ok),
            ("f2", Ok),
            ("f3", Ok),
            ("f4", Ok),
            ("f5", Failed),
            ("f6", Ok)
        ]
    );
    let why = part.features[4].message.as_deref().unwrap();
    assert!(why.contains("Front corner"), "{why}");
    assert_eq!(part.features[4].code.as_deref(), Some("reference_lost"));
    // A sketch says where everything in it is, and how much of it can move.
    let sketch = part.features[2].sketch.as_deref().unwrap();
    assert_eq!(sketch.state.points["p3"], [20.0, 41.0]);
    assert_eq!(sketch.state.freedom, 8);
    assert_eq!(sketch.frame.z, [0.0, 0.0, 1.0]);
    assert!(part.features[3].sketch.is_none() && part.features[3].code.is_none());
    let lost = &part.features[4].lost[0];
    assert_eq!(
        (lost.kind, lost.name.as_str()),
        (RefKind::Edge, "f2:side:l1|f2:side:l9")
    );
    assert!(lost.candidates[0].name.contains("f2:side:l1"), "{lost:?}");
    // Two bodies and what is on them, in numbers.
    let bodies: Vec<_> = part
        .bodies
        .iter()
        .map(|b| (b.name.as_str(), b.volume))
        .collect();
    assert_eq!(bodies.len(), 2);
    assert!((bodies.iter().map(|b| b.1).sum::<f64>() - 20_000.0).abs() < 1e-6);
    assert_eq!(part.bodies[0].label, "Block", "{:?}", part.bodies);
    let count = |k: RefKind| part.named.iter().filter(|n| n.kind == k).count();
    assert_eq!(
        [RefKind::Face, RefKind::Edge, RefKind::Vertex].map(count),
        [12, 24, 16]
    );
    let exact = part.named.iter().filter(|n| n.exact).count();
    assert_eq!(exact, part.summary.names.count as usize);
    let frame = &part.summary.frames["f6"];
    assert_eq!(frame.z, [1.0, 0.0, 0.0]);
    // The files lie one after the other, and each is what its key says.
    let mut rest = files.as_slice();
    for m in &part.meshes {
        let (file, after) = rest.split_at(usize::try_from(m.bytes).unwrap());
        assert_eq!(blake3::hash(file).to_hex().to_string(), m.key);
        assert!(!MeshFile::decode(file).unwrap().triangles.is_empty());
        rest = after;
    }
    assert!(rest.is_empty() && part.meshes.len() == 2);
    // Once the document has the record, it is not sent again and nothing else
    // is different.
    assert_eq!(part.records.keys().collect::<Vec<_>>(), ["f4"]);
    let mut doc = rw_part::document::parse("parts/parted.part.toml", PARTED).unwrap();
    doc.feature_mut("f4").unwrap().record = Some(part.records["f4"].clone());
    let text = rw_part::document::format(&doc);
    let (again, same) = built(worker.try_ask(2, request(&text)).unwrap());
    assert!(again.records.is_empty(), "{:?}", again.records);
    assert_eq!(
        (&again.summary, &again.meshes),
        (&part.summary, &part.meshes)
    );
    assert!(same == files);
    // A document that does not read is refused, and the worker goes on.
    let refused = worker
        .try_ask(3, request("format = 1\nnme = 2\n"))
        .unwrap_err();
    assert_eq!(refused.code, CadErrorCode::BadRequest);
    assert_eq!(worker.ask(4, Call::Shutdown), Output::Done);
    worker.ends();
}

#[test]
fn a_part_is_measured_picked_and_exported() {
    let mut worker = Worker::start();
    worker.greet(pin());
    // Asked first: the worker builds what it does not have.
    let near = |what, at| {
        Call::PickPart(Box::new(PickPart {
            part: part(PARTED),
            what,
            at,
        }))
    };
    let Output::Picked(p) = worker.ask(1, near(RefKind::Face, [60.0, 20.0, 5.0])) else {
        panic!("not picked")
    };
    assert_eq!(p.found.len(), 1);
    assert_eq!(p.found[0].name, "f2:side:l2");
    let (made, _) = built(worker.try_ask(2, request(PARTED)).unwrap());
    let measure = |a: Target, b: Option<Target>| {
        Call::MeasurePart(Box::new(MeasurePart {
            part: part(PARTED),
            a,
            b,
        }))
    };
    let of = |kind, name: &str| Target {
        kind,
        name: name.into(),
    };
    let [one, other] = [0, 1].map(|i| of(RefKind::Body, &made.bodies[i].name));
    let Output::Measured(m) = worker.ask(3, measure(one, Some(other))) else {
        panic!("not measured")
    };
    assert!((m.distance.unwrap() - 10.0).abs() < 1e-9, "{m:?}");
    let e = worker
        .try_ask(4, measure(of(RefKind::Face, "f2:side:l9"), None))
        .unwrap_err();
    assert_eq!(e.code, CadErrorCode::BadRequest);
    let export = |document: &str, format| {
        Call::ExportPart(Box::new(ExportPart {
            part: part(document),
            format,
        }))
    };
    let step = || {
        export(
            PARTED,
            PartFormat::Step {
                product: "Parted".into(),
            },
        )
    };
    let (Output::PartExported(said), file) = worker.try_ask(5, step()).unwrap() else {
        panic!("not exported")
    };
    assert_eq!(said.files.len(), 1);
    assert_eq!(said.files[0].bytes, file.len() as u64);
    assert_eq!(said.files[0].faces_by_surface["plane"], 12);
    assert!(file.starts_with(b"ISO-10303-21;"));
    let mesh = export(PARTED, PartFormat::Mesh { chord_mm: 0.5 });
    let (Output::PartExported(said), files) = worker.try_ask(6, mesh).unwrap() else {
        panic!("not exported")
    };
    let mut rest = files.as_slice();
    for (f, b) in said.files.iter().zip(&made.bodies) {
        assert_eq!(f.body.as_ref(), Some(&b.name));
        let (file, after) = rest.split_at(usize::try_from(f.bytes).unwrap());
        assert_eq!(MeshFile::decode(file).unwrap().faces.len(), 6);
        rest = after;
    }
    assert!(rest.is_empty() && said.files.len() == 2);
    // The cut left two blocks, each of which is a plate, and the outline of one.
    let check = |body: &str| {
        Call::CheckPlate(Box::new(CheckPlate {
            part: part(PARTED),
            body: body.into(),
        }))
    };
    let Output::Plate(said) = worker.ask(8, check(&made.bodies[0].name)) else {
        panic!("not checked")
    };
    let plate = said.plate.unwrap();
    assert!((plate.thickness - 10.0).abs() < 1e-9, "{plate:?}");
    let outline = |face: &str| {
        Call::OutlineFace(Box::new(OutlineFace {
            part: part(PARTED),
            face: face.into(),
        }))
    };
    let Output::Outline(o) = worker.ask(9, outline(&plate.face)) else {
        panic!("no outline")
    };
    assert_eq!((o.loops.len(), o.loops[0].curves.len()), (1, 4));
    for call in [check("f99"), outline("f99:top")] {
        let e = worker.try_ask(10, call).unwrap_err();
        assert_eq!(e.code, CadErrorCode::BadRequest);
    }
    // A part with no body has no file.
    let nothing = "format = 1\nname = \"Nothing\"\n";
    let empty = export(nothing, PartFormat::Mesh { chord_mm: 0.5 });
    assert_eq!(
        worker.try_ask(7, empty).unwrap_err().code,
        CadErrorCode::BadRequest
    );
    // Another process writes the same bytes.
    let mut second = Worker::start();
    second.greet(pin());
    assert!(second.try_ask(1, step()).unwrap().1 == file);
}

/// A tube 300 long, 46 inside and 50 outside, from x = 0, as the exporter
/// writes it.
fn tube() -> ComponentShape {
    let program = serde_json::json!({ "version": 2, "ops": [
        { "wire": {
            "frame": STAY, "start": [0, 23],
            "segs": [
                { "line": { "to": [300, 23] } }, { "line": { "to": [300, 25] } },
                { "line": { "to": [0, 25] } }, { "line": { "to": [0, 23] } },
            ],
        } },
        { "face": { "holes": 0 } },
        { "revolve": { "origin": [0, 0, 0], "dir": [1, 0, 0] } },
    ] });
    ComponentShape {
        id: "bt".into(),
        solids: vec![ComponentSolid {
            name: String::new(),
            program: serde_json::from_value(program).unwrap(),
            copies: vec![STAY],
        }],
    }
}

/// The block of `PARTED` less what the tube takes of it.
const FITTED: &str = r#"
[[features]]
id = "f7"
name = "Fit the tube"
kind = "boolean"
operation = "subtract"
target = { body = "f2" }
tools = [{ component = "bt" }]
"#;

#[test]
fn a_component_is_built_and_cuts_a_part() {
    let mut worker = Worker::start();
    worker.greet(pin());
    let ask = |shape| Call::BuildShape(Box::new(BuildShape { shape }));
    let Output::ShapeBuilt(s) = worker.ask(1, ask(tube())) else {
        panic!("not a shape")
    };
    let want = std::f64::consts::PI * (625.0 - 529.0) * 300.0;
    assert!((s.bodies[0].volume - want).abs() < 1e-6 * want, "{s:?}");
    let faces: Vec<&str> = s.frames.iter().map(|f| f.face.as_str()).collect();
    assert_eq!(faces, ["aft", "bore", "fore", "outer"]);
    let mut other = tube();
    other.solids[0].program.version = 1;
    let e = worker.try_ask(2, ask(other)).unwrap_err();
    assert_eq!(e.code, CadErrorCode::BadRequest);
    assert!(e.message.starts_with("not available for `bt`: "), "{e}");

    let whole = PARTED.split("[[features]]\nid = \"f3\"").next().unwrap();
    let mut with = part(&format!("{whole}{FITTED}"));
    with.uses.components = vec![tube()];
    let build = Call::BuildPart(Box::new(with));
    let (cut, _) = built(worker.try_ask(3, build).unwrap());
    assert!(
        (cut.features.iter()).all(|f| f.status == FeatureStatus::Ok),
        "{:?}",
        cut.features
    );
    // The wall crosses the block between y = sqrt(23^2 - z^2) and the same of
    // 25, for z from 0 to 10, along all 60 mm of it.
    let under = |r: f64| 5.0 * (r * r - 100.0).sqrt() + r * r / 2.0 * (10.0 / r).asin();
    let want = 24_000.0 - 60.0 * (under(25.0) - under(23.0));
    assert!(
        (cut.summary.volume - want).abs() < 1e-4,
        "{}",
        cut.summary.volume
    );
    let face = |n: &str| cut.named.iter().any(|f| f.exact && f.name == n);
    assert!(face("f7:bt/bore") && face("f7:bt/outer"), "{:?}", cut.named);
}

/// A part and a component of one scene, asked about together and placed twice.
#[test]
fn placed_solids_are_checked() {
    let mut worker = Worker::start();
    worker.greet(pin());
    let block = PARTED.split("[[features]]\nid = \"f3\"").next().unwrap();
    let at = |x: f64, y: f64| {
        let mut m = STAY;
        (m[0][3], m[1][3]) = (x, y);
        m
    };
    let placed = |id: &str, of: SolidSource, pose| PlacedSolid {
        id: id.into(),
        of,
        pose,
    };
    let part_0 = |body: Option<&str>| SolidSource::Part {
        part: 0,
        body: body.map(str::to_owned),
    };
    let scene = SolidScene {
        parts: vec![part(block)],
        shapes: vec![tube()],
        solids: vec![
            placed("block", part_0(None), at(0.0, 25.0)),
            placed("beside", part_0(Some("f2")), at(60.0, 25.5)),
            placed("bt", SolidSource::Shape { shape: 0 }, STAY),
        ],
    };
    let ask = |scene: &SolidScene, asks: &[SolidAsk]| {
        Call::CheckSolids(Box::new(CheckSolids {
            scene: scene.clone(),
            asks: asks.to_vec(),
        }))
    };
    let all = [
        SolidAsk::Meetings { pairs: None },
        SolidAsk::ThinnestWall { solid: "bt".into() },
        SolidAsk::Openings {
            solid: "bt".into(),
            face: Some("bore".into()),
            reach: 5.0,
        },
        SolidAsk::Openings {
            solid: "block".into(),
            face: None,
            reach: 5.0,
        },
    ];
    let Output::SolidsChecked(said) = worker.ask(1, ask(&scene, &all)) else {
        panic!("not checked")
    };
    let [
        SolidAnswer::Meetings(m),
        SolidAnswer::Wall(w),
        SolidAnswer::Openings(o),
        SolidAnswer::NotChecked(why),
    ] = said.answers.as_slice()
    else {
        panic!("{said:?}")
    };
    // The block stands on the tube; the other is half a millimetre off it.
    let how: Vec<&Meets> = m.iter().map(|m| &m.how).collect();
    assert_eq!(how, [&Meets::Contact, &Meets::Contact, &Meets::Apart]);
    assert!((w.thickness - 2.0).abs() < 1e-9, "{w:?}");
    assert_eq!((w.min[0], w.max[0]), (0.0, 300.0));
    assert!(
        o[0].ends.iter().all(|e| e.covered() == Some(false)),
        "{o:?}"
    );
    assert!(why.contains("`block`"), "{why}");

    let export = Call::ExportSolids(Box::new(ExportSolids {
        scene: scene.clone(),
        product: "Section".into(),
    }));
    let (Output::SolidsExported(said), file) = worker.try_ask(3, export).unwrap() else {
        panic!("not exported")
    };
    assert_eq!(said.bytes, file.len() as u64);
    let names: Vec<&str> = said.bodies.iter().map(|b| b.name.as_str()).collect();
    assert_eq!(names, ["block", "beside", "bt"]);
    assert_eq!(said.bodies[1].min, [60.0, 25.5, 0.0]);
    assert!(file.starts_with(b"ISO-10303-21;"));

    let mut gone = scene.clone();
    gone.solids[2].of = SolidSource::Shape { shape: 3 };
    let e = worker.try_ask(2, ask(&gone, &all)).unwrap_err();
    assert_eq!(e.code, CadErrorCode::BadRequest);
}

/// A round body of radius 6 and 10 mm high, and a part cut out of a block by
/// `tool`.
const PLUG: &str = r#"format = 1
name = "Plug"

[[features]]
id = "f1"
name = "Round"
kind = "sketch"
on = { plane = "xy" }
entities = [
  { id = "p1", type = "point", at = [0, 0] },
  { id = "c1", type = "circle", center = "p1", radius = 6 },
]

[[features]]
id = "f2"
name = "Rise"
kind = "extrude"
profiles = { sketch = "f1" }
distance = "10 mm"
operation = "new_body"
"#;

fn block_without(tool: &str) -> String {
    let block = PLUG.replace("radius = 6", "radius = 20");
    let cut = r#"
[[features]]
id = "f3"
name = "Seat"
kind = "boolean"
operation = "subtract"
target = { body = "f2" }
tools = [{ part = "TOOL" }]
"#;
    format!("{block}{}", cut.replace("TOOL", tool))
}

fn volume_of(answer: Result<(Output, Vec<u8>), CadError>) -> f64 {
    let (Output::PartBuilt(built), _) = answer.unwrap() else {
        panic!("not built")
    };
    for f in &built.features {
        assert_eq!(f.status, FeatureStatus::Ok, "{f:?}");
    }
    built.summary.volume
}

#[test]
fn a_part_is_made_with_a_file_and_with_another_part() {
    use std::f64::consts::PI;
    let near = |got: f64, want: f64| assert!((got - want).abs() < 1e-6 * want, "{got} {want}");
    let mut worker = Worker::start();
    worker.greet(pin());
    let written = Call::ExportPart(Box::new(ExportPart {
        part: part(PLUG),
        format: PartFormat::Step {
            product: "Plug".to_owned(),
        },
    }));
    let (_, step) = worker.try_ask(1, written).unwrap();

    let file = BodyFile::new("plug", &step);
    let ask = Call::ReadBody(Box::new(ReadBody { file: file.clone() }));
    let (Output::BodyRead(read), _) = worker.send(2, ask.clone(), &step).unwrap() else {
        panic!("not read")
    };
    assert_eq!(
        (read.bodies.len(), read.bodies[0].label.as_str()),
        (1, "Plug")
    );
    near(read.volume, PI * 36.0 * 10.0);
    assert!((read.max[0] - 6.0).abs() < 1e-6 && (read.max[2] - 10.0).abs() < 1e-6);
    let e = worker.try_ask(3, ask).unwrap_err();
    assert_eq!(e.code, CadErrorCode::BadRequest);

    let want = PI * (400.0 - 36.0) * 10.0;
    let with_file = BuildPart {
        uses: MadeWith {
            bodies: vec![file.clone()],
            ..MadeWith::default()
        },
        ..part(&block_without("plug"))
    };
    let call = |p: &BuildPart| Call::BuildPart(Box::new(p.clone()));
    near(volume_of(worker.send(4, call(&with_file), &step)), want);
    // Every question about the part carries the file again.
    let measured = Call::MeasurePart(Box::new(MeasurePart {
        part: with_file.clone(),
        a: Target {
            kind: RefKind::Body,
            name: "f2".to_owned(),
        },
        b: None,
    }));
    assert!(worker.send(5, measured, &step).is_ok());

    // A part made with the file, and one made with that part: what is cut out
    // of it is what is left of a block once the plug is out.
    let source = |id: &str, document: &str| PartSource {
        id: id.to_owned(),
        ..part(document).part
    };
    let ring = BuildPart {
        uses: MadeWith {
            parts: vec![source("ring", &block_without("plug"))],
            bodies: vec![file],
            ..MadeWith::default()
        },
        ..part(&block_without("ring"))
    };
    near(
        volume_of(worker.send(6, call(&ring), &step)),
        PI * 36.0 * 10.0,
    );

    // One that is not there, or does not build, fails the feature alone.
    let missing = part(&block_without("plug"));
    let broken = BuildPart {
        uses: MadeWith {
            parts: vec![source("plug", &block_without("nothing"))],
            ..MadeWith::default()
        },
        ..missing.clone()
    };
    for (id, p, code) in [(7, missing, "reference_lost"), (8, broken, "depends")] {
        let Output::PartBuilt(built) = worker.ask(id, call(&p)) else {
            panic!("not built")
        };
        assert_eq!(built.features[2].code.as_deref(), Some(code));
        near(built.summary.volume, PI * 400.0 * 10.0);
    }
}

/// Rounded plates in a row, each pinned to the next: five lines and arcs apiece,
/// six points. 20 of them are 100 curves, 20 of them arcs, under 150
/// constraints and dimensions, and everything hangs together.
fn row_of_plates(n: usize) -> SolveSketch {
    let mut entities = Vec::new();
    let mut constraints = Vec::new();
    let mut dimensions = Vec::new();
    let mut values = BTreeMap::new();
    let mut rule = |kind: &str, of: Vec<String>| {
        let id = format!("k{}", constraints.len() + 1);
        constraints.push(json!({ "id": id, "type": kind, "of": of }));
    };
    let mut size = |kind: &str, of: Vec<String>, along: Option<&str>, v: f64| {
        let i = dimensions.len();
        let mut d = json!({
            "id": format!("d{}", i + 1), "type": kind, "of": of, "value": format!("{v} mm"),
        });
        if let Some(along) = along {
            d["along"] = json!(along);
        }
        dimensions.push(d);
        values.insert(format!("dimensions/{i}/value"), v);
    };
    for i in 0..n {
        let x = 25.0 * i as f64;
        let id = |c: &str, k: usize| format!("{c}{}", 10 * (i + 1) + k);
        let at = [
            [0.0, 0.0],
            [20.0, 0.0],
            [20.0, 9.0],
            [17.0, 12.0],
            [0.0, 12.0],
            [17.0, 9.0],
        ];
        for (k, [dx, y]) in at.into_iter().enumerate() {
            entities.push(json!({ "id": id("p", k), "type": "point", "at": [x + dx, y] }));
        }
        for (k, a, b) in [(0, 0, 1), (1, 1, 2), (2, 3, 4), (3, 4, 0)] {
            let (a, b) = (id("p", a), id("p", b));
            entities.push(json!({ "id": id("l", k), "type": "line", "start": a, "end": b }));
            let way = if k % 2 == 0 { "horizontal" } else { "vertical" };
            rule(way, vec![id("l", k)]);
        }
        entities.push(json!({
            "id": id("a", 0), "type": "arc",
            "center": id("p", 5), "start": id("p", 2), "end": id("p", 3),
        }));
        rule("tangent", vec![id("l", 1), id("a", 0)]);
        rule("tangent", vec![id("l", 2), id("a", 0)]);
        let next = |c: &str, k: usize| format!("{c}{}", 10 * (i + 2) + k);
        if i + 1 < n {
            // One radius for all, and every other gap is given.
            rule("equal", vec![id("a", 0), next("a", 0)]);
            if i % 2 == 0 {
                size("distance", vec![id("p", 1), next("p", 0)], Some("x"), 5.0);
            }
        }
    }
    rule("coincident", vec!["p10".into(), "origin".into()]);
    SolveSketch {
        feature: "f1".to_owned(),
        sketch: json!({
            "kind": "sketch",
            "on": { "plane": "xy" },
            "entities": entities,
            "constraints": constraints,
            "dimensions": dimensions,
        })
        .as_object()
        .unwrap()
        .clone(),
        record: None,
        values,
        part: None,
        fonts: Vec::new(),
        drag: None,
    }
}

fn frame(sketch: &SolveSketch, of: &str, from: [f64; 2], to: [f64; 2]) -> Call {
    Call::SolveSketch(Box::new(SolveSketch {
        drag: Some(SketchDrag {
            of: of.to_owned(),
            from: Some(from),
            to,
        }),
        ..sketch.clone()
    }))
}

/// The letters of a font file of the project, sent with the part and with a
/// sketch of it; another file under the same name gives other letters.
#[test]
fn a_font_travels_with_what_names_it() {
    let mut worker = Worker::start();
    worker.greet(pin());
    let sketch = json!({
        "kind": "sketch",
        "on": { "plane": "xy" },
        "entities": [
            { "id": "p1", "type": "point", "at": [0, 0] },
            { "id": "t1", "type": "text", "at": "p1", "text": "I", "font": "lib/fonts/Own.ttf", "height": "10 mm" },
        ],
    });
    let document = r#"format = 1
name = "Sign"

[[features]]
id = "f1"
name = "Letters"
kind = "sketch"
on = { plane = "xy" }
entities = [
  { id = "p1", type = "point", at = [0, 0] },
  { id = "t1", type = "text", at = "p1", text = "I", font = "lib/fonts/Own.ttf", height = "10 mm" },
]

[[features]]
id = "f2"
name = "Raise"
kind = "extrude"
profiles = { sketch = "f1" }
distance = "2 mm"
operation = "new_body"
"#;
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../");
    let read = |p: &str| std::fs::read(format!("{root}{p}")).unwrap();
    let inter = read("crates/rw-cli/assets/fonts/Inter-Regular.ttf");
    let bold = read("crates/rw-cli/assets/fonts/Inter-SemiBold.ttf");
    let own = |file: &[u8]| BodyFile::new("lib/fonts/Own.ttf", file);
    let of = |fonts: Vec<BodyFile>| {
        let mut p = part(document);
        p.uses.fonts = fonts;
        let sizes = [
            ("/features/0/entities/1/height", 10.0),
            ("/features/1/distance", 2.0),
        ];
        let sizes = sizes.map(|(k, v)| (k.to_owned(), v));
        p.part.values.extend(sizes);
        Call::BuildPart(Box::new(p))
    };
    let thin = volume_of(worker.send(1, of(vec![own(&inter)]), &inter));
    let thick = volume_of(worker.send(2, of(vec![own(&bold)]), &bold));
    // A capital I is a bar as tall as a capital; in the heavier font it is wider.
    assert!(
        thin > 2.0 * 10.0 * 0.5 && thick > thin * 1.2,
        "{thin} {thick}"
    );
    let Output::PartBuilt(none) = worker.ask(3, of(Vec::new())) else {
        panic!("not built")
    };
    assert_eq!(none.features[0].code.as_deref(), Some("input"));

    let ask = SolveSketch {
        feature: "f1".to_owned(),
        sketch: sketch.as_object().unwrap().clone(),
        record: None,
        values: [("entities/1/height", 10.0), ("entities/1/turn", 0.0)]
            .map(|(k, v)| (k.to_owned(), v))
            .into(),
        part: None,
        fonts: vec![own(&inter)],
        drag: None,
    };
    let call = Call::SolveSketch(Box::new(ask));
    let (answer, _) = worker.send(4, call, &inter).unwrap();
    let Output::SketchSolved(solved) = answer else {
        panic!("not solved")
    };
    assert_eq!(solved.regions.unwrap().closed.len(), 1);
}

#[test]
fn a_sketch_is_solved_and_dragged_over_the_pipe() {
    let mut worker = Worker::start();
    worker.greet(pin());
    let sketch = row_of_plates(4);
    let Output::SketchSolved(still) = worker.ask(1, Call::SolveSketch(Box::new(sketch.clone())))
    else {
        panic!("not solved")
    };
    assert_eq!(still.state.status, SketchStatus::Under);
    assert_eq!(still.regions.unwrap().closed.len(), 4);
    let mut held = None;
    for i in 1..=10 {
        let to = [70.0 + f64::from(i), 0.0];
        let ask = frame(&sketch, "p31", [70.0, 0.0], to);
        let Output::SketchSolved(now) = worker.ask(1 + i as u64, ask) else {
            panic!("not solved")
        };
        assert!(now.drag.unwrap().reached, "{:?}", now.drag);
        assert!((now.state.points["p31"][0] - to[0]).abs() < 1e-6);
        assert!(now.regions.is_none());
        held = Some(now.state);
    }
    // The gap to the next one is given, so it came along.
    let p = held.unwrap().points;
    assert!((p["p40"][0] - p["p31"][0] - 5.0).abs() < 1e-6);

    let mut gone = sketch;
    gone.values.clear();
    let e = worker
        .try_ask(20, Call::SolveSketch(Box::new(gone)))
        .unwrap_err();
    assert_eq!(e.code, CadErrorCode::BadRequest);
}

#[test]
fn a_tool_changes_a_sketch_and_what_comes_back_is_a_sketch_again() {
    let mut worker = Worker::start();
    worker.greet(pin());
    let sketch = row_of_plates(2);
    let ask = |sketch: SolveSketch, next_id, tool: serde_json::Value| {
        Call::ApplySketchTool(Box::new(ApplySketchTool {
            sketch,
            next_id,
            tool: serde_json::from_value(tool).unwrap(),
        }))
    };
    // The square corner at the top left of the first plate, 20 by 12.
    let round = json!({
        "do": "fillet", "of": ["l12", "l13"], "radius": { "value": "2 mm", "is": 2.0 },
    });
    let Output::SketchChanged(once) = worker.ask(1, ask(sketch.clone(), 100, round)) else {
        panic!("not changed")
    };
    let area = |s: &SketchSolved| {
        let mut all: Vec<f64> = (s.regions.as_ref().unwrap().closed.iter())
            .map(|r| r.area)
            .collect();
        all.sort_by(f64::total_cmp);
        all
    };
    let quarter = 1.0 - std::f64::consts::FRAC_PI_4;
    let plate = 240.0 - 9.0 * quarter;
    let got = area(&once.solved);
    assert!((got[0] - (plate - 4.0 * quarter)).abs() < 1e-6, "{got:?}");
    assert!((got[1] - plate).abs() < 1e-6, "{got:?}");
    assert!(once.next_id > 100 && once.removed.contains(&"p14".to_owned()));
    let last = format!("dimensions/{}/value", once.values.len() - 1);
    assert_eq!(once.values[&last], 2.0);

    // What came back can be asked about, and changed again, as it is.
    let next = SolveSketch {
        sketch: once.sketch.clone(),
        values: once.values.clone(),
        ..sketch.clone()
    };
    let Output::SketchSolved(same) = worker.ask(2, Call::SolveSketch(Box::new(next.clone())))
    else {
        panic!("not solved")
    };
    assert_eq!(*same, once.solved);
    let beside = json!({ "do": "mirror", "of": ["l12"], "line": "y_axis" });
    let Output::SketchChanged(twice) = worker.ask(3, ask(next, once.next_id, beside)) else {
        panic!("not changed")
    };
    assert_eq!(twice.solved.state.freedom, once.solved.state.freedom);

    let gone = json!({ "do": "trim", "of": "l99", "at": [0.0, 0.0] });
    let e = worker.try_ask(4, ask(sketch, 100, gone)).unwrap_err();
    assert_eq!(e.code, CadErrorCode::BadRequest);
    assert!(e.message.contains("l99"), "{e:?}");
}

/// Experiment E5, the worker's share: `cargo test --release -p rw-cad-worker
/// frame_rate -- --ignored --nocapture`, with `RW_CAD_WORKER` naming the worker
/// to time and `RW_PLATES` how many plates each sketch has (`10,20,40`).
#[test]
#[ignore = "a measurement"]
fn the_frame_rate_of_a_drag() {
    let plates = std::env::var("RW_PLATES").unwrap_or_else(|_| "20".into());
    for n in plates.split(',') {
        frame_rate(n.parse().unwrap());
    }
}

fn frame_rate(plates: usize) {
    let mut worker = Worker::start();
    worker.greet(pin());
    let sketch = row_of_plates(plates);
    let count = |list: &str| sketch.sketch[list].as_array().unwrap().len();
    println!(
        "{} points and curves, {} constraints, {} dimensions",
        count("entities"),
        count("constraints"),
        count("dimensions"),
    );
    let first = Instant::now();
    let Output::SketchSolved(still) = worker.ask(1, Call::SolveSketch(Box::new(sketch.clone())))
    else {
        panic!("not solved")
    };
    println!(
        "solved from nothing in {:.1} ms, {} freedoms left, {:?}",
        first.elapsed().as_secs_f64() * 1e3,
        still.state.freedom,
        still.state.status,
    );
    // The far corner of the middle plate goes round in a loop; the round of a
    // plate before it is pulled at, which changes all of them; and the first
    // plate's corner is pulled where its own constraints will not let it.
    let (middle, before) = (plates / 2, plates / 4);
    let (x, r) = (25.0 * (middle as f64 - 1.0), 25.0 * (before as f64 - 1.0));
    let (corner, round) = (format!("p{middle}4"), format!("a{before}0"));
    let loops: [(&str, &str, [f64; 2], [f64; 2]); 3] = [
        ("a corner", &corner, [x, 12.0], [9.0, 6.0]),
        (
            "a round, which all share",
            &round,
            [r + 19.1, 11.1],
            [2.0, 2.0],
        ),
        (
            "a point that cannot leave its line",
            "p11",
            [20.0, 0.0],
            [6.0, 40.0],
        ),
    ];
    for (what, of, from, wide) in loops {
        let mut took: Vec<f64> = Vec::new();
        let (mut reached, mut more, mut left) = (0, 0, 0.0);
        let mut rests: Vec<f64> = Vec::new();
        for i in 0..600 {
            let t = f64::from(i + 1) / 600.0 * std::f64::consts::TAU * 3.0;
            let to = [
                from[0] + wide[0] * t.sin(),
                from[1] + wide[1] * (t.cos() - 1.0),
            ];
            let mut ask = |took: &mut Vec<f64>| {
                let ask = frame(&sketch, of, from, to);
                let start = Instant::now();
                let answer = worker.ask(i as u64 + 2, ask);
                took.push(start.elapsed().as_secs_f64() * 1e3);
                let Output::SketchSolved(now) = answer else {
                    panic!("not solved")
                };
                now.drag.unwrap()
            };
            let drag = ask(&mut took);
            reached += usize::from(drag.reached);
            more += usize::from(drag.more);
            left += (to[0] - drag.at[0]).hypot(to[1] - drag.at[1]) / 600.0;
            // Now and then the pointer rests, and the frame is sent again.
            if drag.more && i % 50 == 49 {
                ask(&mut rests);
            }
        }
        took.sort_by(f64::total_cmp);
        let at = |q: f64| took[((took.len() - 1) as f64 * q).round() as usize];
        let rest = rests.iter().copied().fold(0.0, f64::max);
        println!(
            "{what}: p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms; {reached} of 600 at the pointer, {left:.3} mm from it on average; {more} with more to do, {rest:.2} ms at most when it rests",
            at(0.5),
            at(0.95),
            at(1.0),
        );
    }
}
