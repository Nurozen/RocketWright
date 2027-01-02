//! The wire between a session (the parent) and a CAD worker process.
//!
//! One conversation, on the worker's stdin and stdout, in [`frame`]s:
//!
//! 1. The parent sends a [`Hello`]; the worker answers a [`HelloReply`]: its
//!    own `Hello`, or a refusal when the protocol or the kernel pin differs.
//!    The parent checks the answer too, so either side can be the stale one.
//! 2. The parent sends one [`Request`] at a time; the worker answers each with
//!    a [`Reply`] carrying the same id. Before that it may say what it is at, in
//!    any number of [`Progress`]es, so that the parent knows what to blame.
//! 3. The worker exits when its stdin closes, or after answering
//!    [`Call::Shutdown`].
//!
//! To add a request: a variant in [`Call`] (and its name in [`Call::name`]),
//! a variant in [`Output`] when the answer is new, and an arm in the worker's
//! handler. Bump [`PROTOCOL`] with any change to these types.

mod body;
#[cfg(feature = "doubles")]
pub mod double;
mod error;
mod flat;
pub mod frame;
mod part;
mod serve;
mod sketch;
mod solids;
mod tools;
mod typed;

pub use body::{BodyFile, BodyRead, ReadBody};
pub use error::{CadError, CadErrorCode};
pub use flat::{
    CheckPlate, FaceOutline, OutlineCurve, OutlineFace, OutlineLoop, Plate, PlateCheck,
};
pub use part::{
    Axes, BodyMesh, BodyReport, BuildPart, Candidate, ExportPart, ExportedPart, FeatureReport,
    FeatureStatus, LostReference, MESH_CHORD_MM, MadeWith, MeasurePart, Measurement, Named,
    PICK_MM, PartBuilt, PartExported, PartFormat, PartSource, PartSummary, PartWarning, PickPart,
    Picked, Round, Target, ThreadReport,
};
pub use serve::{Answer, Identity, serve};
pub use sketch::{
    BuiltSketch, Dragged, LoopFault, LoopFaultKind, RuleState, SketchDrag, SketchRegion,
    SketchRegions, SketchSolved, SketchState, SketchStatus, SolveSketch,
};
pub use solids::{
    Bore, BoreFit, COVER_MM3, CheckSolids, Cover, ExportSolids, Meeting, Meets, NO_ROUND_HOLE,
    NOT_IN_BORE, Opening, OpeningEnd, PIN_GAP_MM, PlacedSolid, SolidAnswer, SolidAsk, SolidScene,
    SolidSource, SolidsChecked, SolidsExported, ThinWall,
};
pub use tools::{ApplySketchTool, PatternRow, SketchChanged, SketchTool};
pub use typed::{
    BuildShape, ComponentShape, ComponentSolid, FaceFrame, Motion, PROGRAM_VERSION, ProgramPoint,
    ProgramSeg, STAY, ShapeBuilt, SolidOp, SolidProgram,
};

use serde::{Deserialize, Serialize};

/// Version of everything in this module except [`Hello`] and [`HelloReply`],
/// whose shape must not change: they are how two versions find out they differ.
pub const PROTOCOL: u32 = 10;

/// The only environment variables a worker keeps. The kernel's libraries read
/// theirs (thread counts, tuning switches), and a part must not depend on whose
/// shell started the app: the parent passes nothing else, and the worker drops
/// anything else when it is started by hand.
pub const PASSED_ENV: &[&str] = &["TMPDIR"];

/// The edge, in mm, of the cube [`Call::KernelInfo`] builds.
pub const PROBE_CUBE_MM: f64 = 10.0;

/// What each side says first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u32,
    /// The kernel source the build was made for. Names and geometry can move
    /// between kernel versions, so another pin is refused, not tolerated.
    pub kernel_pin: String,
}

impl Hello {
    /// This build's greeting.
    pub fn new(kernel_pin: impl Into<String>) -> Self {
        Self {
            protocol: PROTOCOL,
            kernel_pin: kernel_pin.into(),
        }
    }

    /// Refuses a peer that speaks another protocol or has another kernel pin.
    pub fn check(&self, peer: &Hello) -> Result<(), CadError> {
        if self.protocol != peer.protocol {
            return Err(CadError::new(
                CadErrorCode::ProtocolMismatch,
                format!(
                    "the CAD worker and RocketWright are from different builds: protocol {} here, {} there",
                    self.protocol, peer.protocol
                ),
            )
            .with_hint(CadError::BUILD_HINT));
        }
        if self.kernel_pin != peer.kernel_pin {
            return Err(CadError::new(
                CadErrorCode::PinMismatch,
                format!(
                    "the CAD worker and RocketWright are from different builds: kernel `{}` here, `{}` there",
                    self.kernel_pin, peer.kernel_pin
                ),
            )
            .with_hint(CadError::BUILD_HINT));
        }
        Ok(())
    }
}

/// The worker's answer to [`Hello`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HelloReply {
    Hello(Hello),
    Refused(CadError),
}

/// Parent to worker: `{"id":7,"kind":"ping"}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub id: u64,
    #[serde(flatten)]
    pub call: Call,
}

/// What a worker can be asked. Large binary inputs travel as the frame's
/// payload, not in here ([`Call::files`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Call {
    /// Answers [`Output::Pong`].
    Ping,
    /// Answers [`Output::KernelInfo`]: proof that a kernel is there and works.
    KernelInfo,
    /// Answers [`Output::PartBuilt`]: one part at one set of values, built
    /// whole. A feature that cannot be built is part of the answer, not an
    /// error of the request.
    BuildPart(Box<BuildPart>),
    /// Answers [`Output::Measured`]. A name that is not in the part is a
    /// [`CadErrorCode::BadRequest`].
    MeasurePart(Box<MeasurePart>),
    /// Answers [`Output::Picked`].
    PickPart(Box<PickPart>),
    /// Answers [`Output::PartExported`]. A part with a feature that fails is
    /// still written, as the others make it: the session decides whether to
    /// ask.
    ExportPart(Box<ExportPart>),
    /// Answers [`Output::Plate`]. A body that is no plate is an answer; a name
    /// that is not in the part is a [`CadErrorCode::BadRequest`].
    CheckPlate(Box<CheckPlate>),
    /// Answers [`Output::Outline`]. A face that is not there or not flat is a
    /// [`CadErrorCode::BadRequest`].
    OutlineFace(Box<OutlineFace>),
    /// Answers [`Output::ShapeBuilt`]: a component of the rocket, built by
    /// itself. A shape the kernel cannot build is a [`CadErrorCode::BadRequest`]
    /// that names the component.
    BuildShape(Box<BuildShape>),
    /// Answers [`Output::SolidsChecked`]: solids where they sit. A name that is
    /// not in the scene is a [`CadErrorCode::BadRequest`]; what the kernel cannot
    /// tell is part of the answer.
    CheckSolids(Box<CheckSolids>),
    /// Answers [`Output::SolidsExported`]: solids where they sit as one STEP
    /// file. One that is not there to be written, and two that would have one
    /// name, are a [`CadErrorCode::BadRequest`]: a file never leaves one out.
    ExportSolids(Box<ExportSolids>),
    /// Answers [`Output::SketchSolved`]: where the constraints and dimensions of
    /// one sketch put everything in it. A sketch that cannot be solved is an
    /// answer; one that names something it does not have is a
    /// [`CadErrorCode::BadRequest`].
    SolveSketch(Box<SolveSketch>),
    /// Answers [`Output::SketchChanged`]: a sketch with something drawn in it, or
    /// changed by a tool. What the tool cannot do is a
    /// [`CadErrorCode::BadRequest`] in words for the person who asked.
    ApplySketchTool(Box<ApplySketchTool>),
    /// Answers [`Output::BodyRead`]: what is in a STEP file. One without a closed
    /// solid, or with a solid that is not sound, is a
    /// [`CadErrorCode::BadRequest`].
    ReadBody(Box<ReadBody>),
    /// Answers [`Output::Done`], then the worker exits.
    Shutdown,
    /// Misbehaves on purpose (stand-in worker only).
    #[cfg(feature = "doubles")]
    Test(TestCall),
}

impl Call {
    /// The `kind` on the wire, for messages.
    pub fn name(&self) -> &'static str {
        match self {
            Call::Ping => "ping",
            Call::KernelInfo => "kernel_info",
            Call::BuildPart(_) => "build_part",
            Call::MeasurePart(_) => "measure_part",
            Call::PickPart(_) => "pick_part",
            Call::ExportPart(_) => "export_part",
            Call::CheckPlate(_) => "check_plate",
            Call::OutlineFace(_) => "outline_face",
            Call::BuildShape(_) => "build_shape",
            Call::CheckSolids(_) => "check_solids",
            Call::ExportSolids(_) => "export_solids",
            Call::SolveSketch(_) => "solve_sketch",
            Call::ApplySketchTool(_) => "apply_sketch_tool",
            Call::ReadBody(_) => "read_body",
            Call::Shutdown => "shutdown",
            #[cfg(feature = "doubles")]
            Call::Test(_) => "test",
        }
    }
}

/// Faults and probes the supervisor's tests ask the stand-in worker for.
#[cfg(feature = "doubles")]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum TestCall {
    Sleep {
        ms: u64,
    },
    /// Takes `mb` MiB for the rest of the process's life, then sleeps.
    Allocate {
        mb: u64,
        then_sleep_ms: u64,
    },
    Panic,
    Exit {
        code: i32,
    },
    /// Writes bytes that are not a frame where the reply should be.
    Garbage,
    /// Answers the names of the environment variables the worker sees.
    Env,
    /// Answers the request's payload back.
    Echo,
    /// Says that it starts on each of these, `ms` after the one before, and
    /// takes as long for the last.
    Steps {
        steps: Vec<Step>,
        ms: u64,
    },
}

/// What a worker starts on, told when it starts. The parent holds the clock: one
/// feature has a limit of its own, and everything else that of the request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// A feature, or another size of one that failed.
    Feature { part: String, id: String },
    /// The mesh of a body.
    Mesh { body: String },
    /// Nothing that has a name.
    Rest,
}

/// Worker to parent, while a request runs: `{"step":{"mesh":{"body":"f2.body1"}}}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub step: Step,
}

impl Progress {
    /// Reads `message` if it is one. A reply may be long, and is not read here.
    pub fn of(message: &str) -> Option<Result<Progress, serde_json::Error>> {
        (message.starts_with("{\"step\":")).then(|| serde_json::from_str(message))
    }
}

/// Worker to parent: `{"id":7,"result":{…}}` or `{"id":7,"error":{…}}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reply {
    pub id: u64,
    #[serde(flatten)]
    pub body: ReplyBody,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReplyBody {
    Result(Output),
    Error(CadError),
}

/// What a worker was built from, and one solid its kernel built.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KernelInfo {
    /// SolidCraft's version.
    pub solidcraft: String,
    /// The version of SolidCore, the kernel under it.
    pub solidcore: String,
    /// The volume the kernel measured of a cube of edge [`PROBE_CUBE_MM`].
    pub cube_mm3: f64,
}

/// What a worker answers. Large binary results travel as the frame's payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Output {
    Done,
    Pong {
        pid: u32,
    },
    KernelInfo(KernelInfo),
    /// Its payload is the mesh files of [`PartBuilt::meshes`], one after
    /// another.
    PartBuilt(Box<PartBuilt>),
    Measured(Measurement),
    Picked(Picked),
    /// Its payload is the files of [`PartExported::files`].
    PartExported(PartExported),
    Plate(PlateCheck),
    Outline(FaceOutline),
    ShapeBuilt(Box<ShapeBuilt>),
    SolidsChecked(SolidsChecked),
    /// Its payload is the file.
    SolidsExported(SolidsExported),
    SketchSolved(Box<SketchSolved>),
    SketchChanged(Box<SketchChanged>),
    BodyRead(Box<BodyRead>),
    #[cfg(feature = "doubles")]
    Env {
        names: Vec<String>,
    },
}
