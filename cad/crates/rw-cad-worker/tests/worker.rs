//! The worker program as a session drives it: started, greeted, asked, ended.
//! How a session copes with one that misbehaves is tested without a kernel, in
//! `crates/rw-project/tests/cad_worker.rs`.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::collections::BTreeMap;
use std::io::Read;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use rw_part::mesh::MeshFile;
use rw_part::worker::frame::{FrameLimits, read_frame, write_frame};
use rw_part::worker::{
    BuildPart, CadError, CadErrorCode, Call, DeadlineClass, FeatureStatus, Hello, HelloReply,
    Output, PROBE_CUBE_MM, PartBuilt, PartSource, Reply, ReplyBody, Request,
};

struct Worker {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: ChildStdout,
}

impl Worker {
    fn start() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_rw-cad-worker"))
            .arg("batch")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Self {
            stdin: child.stdin.take(),
            stdout: child.stdout.take().unwrap(),
            child,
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
        let limits = FrameLimits::default();
        let request = Request {
            id,
            deadline: DeadlineClass::Call,
            call,
        };
        write_frame(self.stdin.as_mut().unwrap(), &request, &[], &limits).unwrap();
        let (reply, payload) = read_frame::<Reply>(&mut self.stdout, &limits)
            .unwrap()
            .unwrap();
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

/// `<tag>@<commit>` from the PIN file, as `rw-project`'s build script reads it.
fn pin() -> String {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../third_party/solidcraft/PIN"
    );
    let text = std::fs::read_to_string(path).unwrap();
    let value = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(key))
            .unwrap()
            .trim()
    };
    format!("{}@{}", value("tag="), value("commit="))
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
    let doc = rw_part::document::parse("parts/parted.part.toml", document);
    let mut values: BTreeMap<String, f64> = (doc.iter())
        .flat_map(|d| d.values())
        .map(|(at, ..)| (at, 0.0))
        .collect();
    values.insert("/features/1/distance".into(), 10.0);
    values.insert("/features/4/radius".into(), 1.0);
    Call::BuildPart(Box::new(BuildPart {
        key: "k".into(),
        part: PartSource {
            id: "parted".into(),
            document: document.into(),
            values,
        },
        uses: Vec::new(),
    }))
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
