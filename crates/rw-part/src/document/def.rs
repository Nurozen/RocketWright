//! The feature definitions: one table that the document's parser and
//! formatter, the dialogs, the agent tools' schema and the reference docs all
//! read, so none of them can say something the others do not.
//!
//! To add a kind, add a row to [`KINDS`] and a variant to [`FeatureKind`]; to
//! add an option, add a field to its row. An option every existing document
//! already had implicitly needs a default that keeps their shapes.
//!
//! # Conventions the rows rely on
//!
//! - Origin planes, each seen from the side its normal points to: `xy` has x
//!   along +X, y along +Y and normal +Z; `yz` has +Y, +Z and +X; `xz` has +X,
//!   +Z and -Y.
//! - "Forward" is along the normal of a sketch's plane, after its `flip`.
//! - A field whose [`FieldDef::when`] does not hold is not written. Every
//!   other field is always written, with its default when nothing was said, so
//!   a later change of a default never changes a saved part.
//! - Limits judge plain numbers only; an expression is judged once it has a
//!   value.

use serde::{Deserialize, Serialize};

use super::value::QuantityKind;

mod finishing;
mod shaping;

use finishing::{DRAFT, EMBOSS, HELIX, OFFSET_FACE, THICKEN, THREAD, VARIABLE_FILLET};
pub use finishing::{MAX_HELIX_TURNS, MAX_THREAD_TURNS};
pub use shaping::MAX_SECTIONS;
use shaping::{DELETE_BODY, LOFT, SHELL, SPLIT, SWEEP, TRANSFORM};

/// What a reference may point at. The spelling is the key a reference is
/// written under (`{ face = "...", label = "..." }`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefKind {
    /// A face of a body, by persistent name.
    Face,
    /// An edge of a body, by persistent name.
    Edge,
    /// A corner of a body, by persistent name.
    Vertex,
    /// A body, by persistent name.
    Body,
    /// `xy`, `yz`, `xz`, or the id of a plane feature.
    Plane,
    /// `x`, `y`, `z`, or the id of an axis feature.
    Axis,
    /// `origin`, or the id of a point feature.
    Point,
    /// `origin`, or the id of a mate frame feature.
    Frame,
    /// The id of a sketch feature.
    Sketch,
    /// `<sketch id>/<point id>`.
    SketchPoint,
    /// `<sketch id>/<curve id>`.
    SketchCurve,
    /// The id of a feature.
    Feature,
    /// A component of the rocket, by its id there.
    Component,
    /// Another part document of the project, by its id: at its default values,
    /// its coordinates laid over this part's.
    Part,
}

impl RefKind {
    pub const ALL: [RefKind; 14] = [
        RefKind::Face,
        RefKind::Edge,
        RefKind::Vertex,
        RefKind::Body,
        RefKind::Plane,
        RefKind::Axis,
        RefKind::Point,
        RefKind::Frame,
        RefKind::Sketch,
        RefKind::SketchPoint,
        RefKind::SketchCurve,
        RefKind::Feature,
        RefKind::Component,
        RefKind::Part,
    ];

    /// The key a reference of this kind is written under.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            RefKind::Face => "face",
            RefKind::Edge => "edge",
            RefKind::Vertex => "vertex",
            RefKind::Body => "body",
            RefKind::Plane => "plane",
            RefKind::Axis => "axis",
            RefKind::Point => "point",
            RefKind::Frame => "frame",
            RefKind::Sketch => "sketch",
            RefKind::SketchPoint => "sketch_point",
            RefKind::SketchCurve => "sketch_curve",
            RefKind::Feature => "feature",
            RefKind::Component => "component",
            RefKind::Part => "part",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<RefKind> {
        RefKind::ALL.into_iter().find(|k| k.key() == key)
    }

    /// The names of this kind that exist in every part.
    #[must_use]
    pub const fn built_in(self) -> &'static [&'static str] {
        match self {
            RefKind::Plane => &["xy", "yz", "xz"],
            RefKind::Axis => &["x", "y", "z"],
            RefKind::Point | RefKind::Frame => &["origin"],
            _ => &[],
        }
    }

    /// What the name says, for people and agents.
    #[must_use]
    pub const fn names(self) -> &'static str {
        match self {
            RefKind::Face => "persistent name of a face, as the part tools list it",
            RefKind::Edge => "persistent name of an edge, as the part tools list it",
            RefKind::Vertex => "persistent name of a corner, as the part tools list it",
            RefKind::Body => "persistent name of a body, as the part tools list it",
            RefKind::Plane => "`xy`, `yz`, `xz`, or the id of a plane feature",
            RefKind::Axis => "`x`, `y`, `z`, or the id of an axis feature",
            RefKind::Point => "`origin`, or the id of a point feature",
            RefKind::Frame => "`origin`, or the id of a mate frame feature",
            RefKind::Sketch => "id of a sketch feature",
            RefKind::SketchPoint => "a sketch's id and a point in it, as `f1/p3`",
            RefKind::SketchCurve => "a sketch's id and a curve in it, as `f1/l3`",
            RefKind::Feature => "id of a feature",
            RefKind::Component => "id of a component of the rocket",
            RefKind::Part => "id of another part or imported body",
        }
    }
}

/// One option of a choice.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Choice {
    pub name: &'static str,
    pub summary: &'static str,
}

/// The type of a field.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FieldType {
    /// A number with a unit, or an expression.
    Quantity {
        quantity: QuantityKind,
    },
    Boolean,
    Text,
    Choice {
        options: &'static [Choice],
    },
    /// References, each of one of the kinds `of`: a single one when `max` is
    /// 1, else a list of at least `min`.
    Reference {
        of: &'static [RefKind],
        min: u32,
        max: Option<u32>,
    },
    /// Closed regions of one sketch.
    Profiles,
}

/// What a field holds when nothing was said.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    /// A value as it is written in the file.
    Quantity(&'static str),
    Boolean(bool),
    Text(&'static str),
    Choice(&'static str),
    /// One of the names every part has.
    Reference(RefKind, &'static str),
    /// An empty list.
    Empty,
}

/// Holds when the choice, switch or single reference `field` has one of the
/// values `is` (`true` and `false` for a switch, the kind for a reference).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct When {
    pub field: &'static str,
    pub is: &'static [&'static str],
}

/// An end of a range, in mm, degrees, or as a plain number.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Limit {
    pub value: f64,
    /// False: the value itself is outside.
    pub inclusive: bool,
}

/// Where the value of a dimension that measures `of` may lie. Two lines make an
/// angle of half a turn at most; more would be another angle than the one given.
pub(super) fn dimension_range(of: QuantityKind) -> (Option<Limit>, Option<Limit>) {
    let limit = |value| Limit {
        value,
        inclusive: true,
    };
    let most = (of == QuantityKind::Angle).then(|| limit(180.0));
    (Some(limit(0.0)), most)
}

/// One field of a feature kind.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct FieldDef {
    pub name: &'static str,
    /// The label of the field in a dialog.
    pub title: &'static str,
    #[serde(flatten)]
    pub ty: FieldType,
    /// `None`: the field must be given.
    pub default: Option<Preset>,
    /// Every condition must hold for the field to exist.
    pub when: &'static [When],
    pub min: Option<Limit>,
    pub max: Option<Limit>,
    pub summary: &'static str,
    /// It came after documents were saved without it. At its default it is not
    /// written, so that those keep their text and their hash.
    #[serde(skip)]
    pub later: bool,
}

impl FieldDef {
    const fn new(
        name: &'static str,
        title: &'static str,
        ty: FieldType,
        summary: &'static str,
    ) -> FieldDef {
        FieldDef {
            name,
            title,
            ty,
            default: None,
            when: &[],
            min: None,
            max: None,
            summary,
            later: false,
        }
    }

    const fn later(mut self) -> FieldDef {
        self.later = true;
        self
    }

    const fn or(mut self, default: Preset) -> FieldDef {
        self.default = Some(default);
        self
    }

    const fn when(mut self, when: &'static [When]) -> FieldDef {
        self.when = when;
        self
    }

    const fn above(mut self, value: f64) -> FieldDef {
        self.min = Some(Limit {
            value,
            inclusive: false,
        });
        self
    }

    const fn at_least(mut self, value: f64) -> FieldDef {
        self.min = Some(Limit {
            value,
            inclusive: true,
        });
        self
    }

    const fn below(mut self, value: f64) -> FieldDef {
        self.max = Some(Limit {
            value,
            inclusive: false,
        });
        self
    }

    const fn at_most(mut self, value: f64) -> FieldDef {
        self.max = Some(Limit {
            value,
            inclusive: true,
        });
        self
    }
}

/// One feature kind.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct FeatureDef {
    pub kind: FeatureKind,
    /// The kind in words; a new feature is named after it.
    pub title: &'static str,
    pub summary: &'static str,
    /// In the order they are written and shown. A field's conditions name
    /// fields before it.
    pub fields: &'static [FieldDef],
}

impl FeatureDef {
    #[must_use]
    pub fn field(&self, name: &str) -> Option<&'static FieldDef> {
        self.fields.iter().find(|f| f.name == name)
    }
}

macro_rules! kinds {
    ($( $variant:ident => $name:literal, $def:ident; )*) => {
        /// A kind of feature.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
        #[serde(rename_all = "snake_case")]
        pub enum FeatureKind { $( $variant, )* }

        impl FeatureKind {
            pub const ALL: &'static [FeatureKind] = &[$( FeatureKind::$variant, )*];

            /// The spelling in a document.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self { $( FeatureKind::$variant => $name, )* }
            }

            #[must_use]
            pub const fn def(self) -> &'static FeatureDef {
                match self { $( FeatureKind::$variant => &$def, )* }
            }
        }

        /// Every row, in the order kinds are offered.
        pub static KINDS: &[&FeatureDef] = &[$( &$def, )*];
    };
}

kinds! {
    Sketch => "sketch", SKETCH;
    Extrude => "extrude", EXTRUDE;
    Revolve => "revolve", REVOLVE;
    Hole => "hole", HOLE;
    Fillet => "fillet", FILLET;
    Chamfer => "chamfer", CHAMFER;
    LinearPattern => "linear_pattern", LINEAR_PATTERN;
    CircularPattern => "circular_pattern", CIRCULAR_PATTERN;
    Mirror => "mirror", MIRROR;
    Boolean => "boolean", BOOLEAN;
    Shell => "shell", SHELL;
    Sweep => "sweep", SWEEP;
    Loft => "loft", LOFT;
    Helix => "helix", HELIX;
    Draft => "draft", DRAFT;
    VariableFillet => "variable_fillet", VARIABLE_FILLET;
    Thicken => "thicken", THICKEN;
    OffsetFace => "offset_face", OFFSET_FACE;
    Thread => "thread", THREAD;
    Emboss => "emboss", EMBOSS;
    Split => "split", SPLIT;
    Transform => "transform", TRANSFORM;
    DeleteBody => "delete_body", DELETE_BODY;
    Plane => "plane", PLANE;
    Axis => "axis", AXIS;
    Point => "point", POINT;
    MateFrame => "mate_frame", MATE_FRAME;
}

impl FeatureKind {
    #[must_use]
    pub fn from_name(name: &str) -> Option<FeatureKind> {
        FeatureKind::ALL.iter().copied().find(|k| k.name() == name)
    }
}

// ---- shorthand for the rows --------------------------------------------------

const fn quantity(
    name: &'static str,
    title: &'static str,
    quantity: QuantityKind,
    summary: &'static str,
) -> FieldDef {
    FieldDef::new(name, title, FieldType::Quantity { quantity }, summary)
}

const fn length(name: &'static str, title: &'static str, summary: &'static str) -> FieldDef {
    quantity(name, title, QuantityKind::Length, summary)
}

const fn angle(name: &'static str, title: &'static str, summary: &'static str) -> FieldDef {
    quantity(name, title, QuantityKind::Angle, summary)
}

const fn count(name: &'static str, title: &'static str, summary: &'static str) -> FieldDef {
    quantity(name, title, QuantityKind::Count, summary)
}

const fn switch(name: &'static str, title: &'static str, summary: &'static str) -> FieldDef {
    FieldDef::new(name, title, FieldType::Boolean, summary).or(Preset::Boolean(false))
}

const fn choice(
    name: &'static str,
    title: &'static str,
    options: &'static [Choice],
    summary: &'static str,
) -> FieldDef {
    FieldDef::new(name, title, FieldType::Choice { options }, summary)
        .or(Preset::Choice(options[0].name))
}

/// One reference.
const fn one(
    name: &'static str,
    title: &'static str,
    of: &'static [RefKind],
    summary: &'static str,
) -> FieldDef {
    FieldDef::new(
        name,
        title,
        FieldType::Reference {
            of,
            min: 1,
            max: Some(1),
        },
        summary,
    )
}

/// A list of references.
const fn some(
    name: &'static str,
    title: &'static str,
    of: &'static [RefKind],
    min: u32,
    max: Option<u32>,
    summary: &'static str,
) -> FieldDef {
    let f = FieldDef::new(name, title, FieldType::Reference { of, min, max }, summary);
    if min == 0 { f.or(Preset::Empty) } else { f }
}

const fn opt(name: &'static str, summary: &'static str) -> Choice {
    Choice { name, summary }
}

const fn is(field: &'static str, is: &'static [&'static str]) -> When {
    When { field, is }
}

// ---- fields several kinds share ----------------------------------------------

const PROFILES: FieldDef = FieldDef::new(
    "profiles",
    "Profiles",
    FieldType::Profiles,
    "The closed regions of a sketch to use.",
);
const OPERATION: FieldDef = choice(
    "operation",
    "Operation",
    &[
        opt("new_body", "Makes a body of its own."),
        opt("add", "Joins the shape to the bodies."),
        opt("remove", "Cuts the shape out of the bodies."),
        opt(
            "intersect",
            "Keeps what the shape and the bodies have in common.",
        ),
    ],
    "What the shape does to the part.",
);
const BODIES: FieldDef = some(
    "bodies",
    "Bodies",
    &[RefKind::Body],
    0,
    None,
    "The bodies it applies to; an empty list means every body it meets.",
);
const TANGENT_CHAIN: FieldDef = FieldDef::new(
    "tangent_chain",
    "Follow tangent edges",
    FieldType::Boolean,
    "Also takes the edges that run on smoothly from the given ones.",
)
.or(Preset::Boolean(true));
const OVERFLOW: FieldDef = choice(
    "overflow",
    "At a neighbouring edge",
    &[
        opt(
            "keep_edges",
            "Neighbouring edges stay where they are; it is an error if they cannot.",
        ),
        opt(
            "roll_past",
            "The new face may run over a neighbouring edge.",
        ),
    ],
    "What happens where the new face would pass a neighbouring edge.",
);
const COPY_OF: FieldDef = choice(
    "of",
    "Copy",
    &[
        opt("features", "Repeats features, each with its own operation."),
        opt("bodies", "Copies whole bodies."),
    ],
    "What is copied.",
);
const COPIED_FEATURES: FieldDef = some(
    "features",
    "Features",
    &[RefKind::Feature],
    1,
    None,
    "The features to repeat, in the order of the feature list.",
)
.when(&[is("of", &["features"])]);
const COPIED_BODIES: FieldDef = some(
    "bodies",
    "Bodies",
    &[RefKind::Body],
    1,
    None,
    "The bodies to copy.",
)
.when(&[is("of", &["bodies"])]);
const JOIN: FieldDef = switch(
    "join",
    "Join copies",
    "Joins the bodies and their copies into one body where they touch.",
)
.when(&[is("of", &["bodies"])]);

/// What gives a direction or a line to turn about: an edge or sketch line
/// itself, a round face's axis, a mate frame's z axis.
const AXES: &[RefKind] = &[
    RefKind::Axis,
    RefKind::Edge,
    RefKind::SketchCurve,
    RefKind::Face,
    RefKind::Frame,
];
/// What gives a flat plane. A mate frame gives its x-y plane.
const PLANES: &[RefKind] = &[RefKind::Plane, RefKind::Face, RefKind::Frame];
/// What gives a position.
const POSITIONS: &[RefKind] = &[
    RefKind::Point,
    RefKind::Vertex,
    RefKind::SketchPoint,
    RefKind::Edge,
    RefKind::Face,
    RefKind::Frame,
];

// ---- the table -----------------------------------------------------------------

static SKETCH: FeatureDef = FeatureDef {
    kind: FeatureKind::Sketch,
    title: "Sketch",
    summary: "Drawn points and curves on a plane, with constraints and dimensions, for other features to use.",
    fields: &[
        one(
            "on",
            "Plane",
            PLANES,
            "What the sketch lies on. A sketch on a face follows that face.",
        ),
        choice(
            "origin",
            "Origin",
            &[
                opt(
                    "projected",
                    "The part's origin, dropped square onto the face.",
                ),
                opt("center", "The middle of the face."),
            ],
            "Where the sketch's origin lies on the face.",
        )
        .when(&[is("on", &["face"])]),
        switch(
            "flip",
            "Flip",
            "Looks at the plane from behind: the x axis and the normal turn around.",
        ),
        angle(
            "turn",
            "Turn",
            "Turns the sketch's axes about its normal, counter-clockwise.",
        )
        .or(Preset::Quantity("0 deg")),
    ],
};

static EXTRUDE: FeatureDef = FeatureDef {
    kind: FeatureKind::Extrude,
    title: "Extrude",
    summary: "Pushes regions of a sketch along its normal into a solid.",
    fields: &[
        PROFILES,
        OPERATION,
        BODIES.when(&[is("operation", &["add", "remove", "intersect"])]),
        choice(
            "extent",
            "Extent",
            &[
                opt("blind", "A distance from the sketch."),
                opt("symmetric", "Half the distance to each side of the sketch."),
                opt("through_all", "Past everything it meets."),
                opt("up_to_face", "As far as a face or plane."),
            ],
            "How far it goes.",
        ),
        length(
            "distance",
            "Distance",
            "The whole depth, also when it goes to both sides.",
        )
        .above(0.0)
        .when(&[is("extent", &["blind", "symmetric"])]),
        one("to", "Up to", PLANES, "The face or plane it stops at.")
            .when(&[is("extent", &["up_to_face"])]),
        length(
            "to_offset",
            "Offset from the end",
            "How far past the face it goes; less than zero stops short of it.",
        )
        .or(Preset::Quantity("0 mm"))
        .when(&[is("extent", &["up_to_face"])]),
        switch(
            "both_sides",
            "Both sides",
            "Goes through everything on both sides of the sketch.",
        )
        .when(&[is("extent", &["through_all"])]),
        switch(
            "flip",
            "Flip direction",
            "Goes backward from the sketch instead of forward.",
        )
        .when(&[is("extent", &["blind", "through_all", "up_to_face"])]),
        length(
            "start_offset",
            "Start offset",
            "How far from the sketch it starts, along the direction it goes.",
        )
        .or(Preset::Quantity("0 mm"))
        .when(&[is("extent", &["blind", "through_all", "up_to_face"])]),
    ],
};

static REVOLVE: FeatureDef = FeatureDef {
    kind: FeatureKind::Revolve,
    title: "Revolve",
    summary: "Turns regions of a sketch about an axis into a solid.",
    fields: &[
        PROFILES,
        one(
            "axis",
            "Axis",
            AXES,
            "The line to turn about; it lies in the sketch's plane and does not cross the regions.",
        ),
        OPERATION,
        BODIES.when(&[is("operation", &["add", "remove", "intersect"])]),
        choice(
            "extent",
            "Extent",
            &[
                opt("full", "All the way round."),
                opt("partial", "An angle from the sketch."),
                opt("symmetric", "Half the angle to each side of the sketch."),
            ],
            "How far it turns.",
        ),
        angle(
            "angle",
            "Angle",
            "The whole angle, also when it goes to both sides.",
        )
        .above(0.0)
        .below(360.0)
        .when(&[is("extent", &["partial", "symmetric"])]),
        switch(
            "flip",
            "Flip direction",
            "Turns the other way round the axis.",
        )
        .when(&[is("extent", &["partial"])]),
    ],
};

static HOLE: FeatureDef = FeatureDef {
    kind: FeatureKind::Hole,
    title: "Hole",
    summary: "Drills round holes, plain or with a wider mouth for a screw head.",
    fields: &[
        choice(
            "place",
            "Place",
            &[
                opt("sketch_points", "At points of a sketch, square to it."),
                opt("position", "At one named position."),
            ],
            "Where the holes are.",
        ),
        some(
            "points",
            "Points",
            &[RefKind::SketchPoint],
            1,
            None,
            "The sketch points, all of one sketch; one hole each.",
        )
        .when(&[is("place", &["sketch_points"])]),
        one(
            "at",
            "Position",
            &[RefKind::Point, RefKind::Vertex, RefKind::Frame],
            "The middle of the hole's mouth.",
        )
        .when(&[is("place", &["position"])]),
        one(
            "along",
            "Along",
            AXES,
            "The direction to drill in: along a line, or along a frame's z axis.",
        )
        .when(&[is("place", &["position"])]),
        switch(
            "flip",
            "Flip direction",
            "Drills the other way. From a sketch it otherwise drills backward, into the face the sketch lies on.",
        ),
        BODIES,
        choice(
            "mouth",
            "Type",
            &[
                opt("simple", "One diameter."),
                opt("counterbore", "A flat-bottomed recess for a screw head."),
                opt("countersink", "A cone for a flat-head screw."),
            ],
            "The shape of the mouth.",
        ),
        length("diameter", "Diameter", "The hole itself.").above(0.0),
        length("recess_diameter", "Recess diameter", "The counterbore.")
            .above(0.0)
            .when(&[is("mouth", &["counterbore"])]),
        length(
            "recess_depth",
            "Recess depth",
            "How deep the counterbore goes.",
        )
        .above(0.0)
        .when(&[is("mouth", &["counterbore"])]),
        length(
            "sink_diameter",
            "Sink diameter",
            "The countersink's width at the surface.",
        )
        .above(0.0)
        .when(&[is("mouth", &["countersink"])]),
        angle(
            "sink_angle",
            "Sink angle",
            "The whole angle of the countersink's cone.",
        )
        .or(Preset::Quantity("90 deg"))
        .above(0.0)
        .below(180.0)
        .when(&[is("mouth", &["countersink"])]),
        choice(
            "extent",
            "Extent",
            &[
                opt(
                    "through_all",
                    "Past everything it meets, one way unless both_sides is set.",
                ),
                opt("blind", "A depth from the mouth."),
                opt("up_to_face", "As far as a face or plane."),
            ],
            "How deep it goes.",
        ),
        switch(
            "both_sides",
            "Both sides",
            "Goes through everything on both sides of where it starts, as from a sketch in the middle of a part. Without it, a start in the open between two walls goes one way only.",
        )
        .when(&[
            is("extent", &["through_all"]),
            is("mouth", &["simple"]),
        ])
        .later(),
        length(
            "depth",
            "Depth",
            "From the surface to the full-width end of the hole.",
        )
        .above(0.0)
        .when(&[is("extent", &["blind"])]),
        angle(
            "tip_angle",
            "Tip angle",
            "The whole angle of the drilled end; 180 deg is flat.",
        )
        .or(Preset::Quantity("180 deg"))
        .above(0.0)
        .at_most(180.0)
        .when(&[is("extent", &["blind"])]),
        one("to", "Up to", PLANES, "The face or plane it stops at.")
            .when(&[is("extent", &["up_to_face"])]),
        switch(
            "keep_clear",
            "Keep clear",
            "Marks the hole's mouths as ones nothing in the rocket may cover.",
        ),
    ],
};

static FILLET: FeatureDef = FeatureDef {
    kind: FeatureKind::Fillet,
    title: "Fillet",
    summary: "Rounds edges with one radius.",
    fields: &[
        some(
            "edges",
            "Edges",
            &[RefKind::Edge, RefKind::Face],
            1,
            None,
            "The edges to round; a face stands for all of its edges.",
        ),
        length("radius", "Radius", "The radius of the round.").above(0.0),
        TANGENT_CHAIN,
        OVERFLOW,
    ],
};

static CHAMFER: FeatureDef = FeatureDef {
    kind: FeatureKind::Chamfer,
    title: "Chamfer",
    summary: "Cuts edges off flat.",
    fields: &[
        some(
            "edges",
            "Edges",
            &[RefKind::Edge, RefKind::Face],
            1,
            None,
            "The edges to cut; a face stands for all of its edges.",
        ),
        choice(
            "size",
            "Size by",
            &[
                opt("distance", "The same distance on both faces."),
                opt("two_distances", "A distance on each face."),
                opt(
                    "distance_angle",
                    "A distance on one face and an angle to it.",
                ),
            ],
            "How the cut is given.",
        ),
        length(
            "distance",
            "Distance",
            "From the edge along the first face.",
        )
        .above(0.0),
        length(
            "second_distance",
            "Second distance",
            "From the edge along the other face.",
        )
        .above(0.0)
        .when(&[is("size", &["two_distances"])]),
        angle("angle", "Angle", "Between the cut and the first face.")
            .above(0.0)
            .below(180.0)
            .when(&[is("size", &["distance_angle"])]),
        switch(
            "flip",
            "Swap faces",
            "Takes the edge's other face as the first.",
        )
        .when(&[is("size", &["two_distances", "distance_angle"])]),
        TANGENT_CHAIN,
        OVERFLOW,
    ],
};

const SPACING_IS: &[Choice] = &[
    opt("step", "From each copy to the next."),
    opt("total", "From the first to the last."),
];

static LINEAR_PATTERN: FeatureDef = FeatureDef {
    kind: FeatureKind::LinearPattern,
    title: "Linear pattern",
    summary: "Repeats features or bodies in a row, or in rows and columns.",
    fields: &[
        COPY_OF,
        COPIED_FEATURES,
        COPIED_BODIES,
        one("direction", "Direction", AXES, "The way the copies step."),
        switch("flip", "Flip direction", "Steps the other way."),
        count(
            "count",
            "Count",
            "How many there are along the direction, the original included.",
        )
        .at_least(1.0),
        choice(
            "spacing_is",
            "Spacing is",
            SPACING_IS,
            "What the spacing measures.",
        ),
        length("spacing", "Spacing", "The distance along the direction.").above(0.0),
        switch(
            "second",
            "Second direction",
            "Repeats the whole row in a second direction.",
        ),
        one(
            "second_direction",
            "Second direction",
            AXES,
            "The way the rows step.",
        )
        .when(&[is("second", &["true"])]),
        switch(
            "second_flip",
            "Flip second direction",
            "Steps the rows the other way.",
        )
        .when(&[is("second", &["true"])]),
        count(
            "second_count",
            "Second count",
            "How many rows there are, the first included.",
        )
        .at_least(1.0)
        .when(&[is("second", &["true"])]),
        choice(
            "second_spacing_is",
            "Second spacing is",
            SPACING_IS,
            "What the second spacing measures.",
        )
        .when(&[is("second", &["true"])]),
        length(
            "second_spacing",
            "Second spacing",
            "The distance along the second direction.",
        )
        .above(0.0)
        .when(&[is("second", &["true"])]),
        JOIN,
    ],
};

static CIRCULAR_PATTERN: FeatureDef = FeatureDef {
    kind: FeatureKind::CircularPattern,
    title: "Circular pattern",
    summary: "Repeats features or bodies around an axis.",
    fields: &[
        COPY_OF,
        COPIED_FEATURES,
        COPIED_BODIES,
        one("axis", "Axis", AXES, "The line the copies turn about."),
        switch("flip", "Flip direction", "Goes round the other way."),
        count(
            "count",
            "Count",
            "How many there are, the original included.",
        )
        .at_least(1.0),
        choice(
            "spread",
            "Spread",
            &[
                opt("full", "Evenly all the way round."),
                opt("step", "An angle from each copy to the next."),
                opt("total", "An angle from the first to the last."),
            ],
            "How the copies are spaced.",
        ),
        angle("angle", "Angle", "The angle the spread is given by.")
            .above(0.0)
            .at_most(360.0)
            .when(&[is("spread", &["step", "total"])]),
        FieldDef::new(
            "turn_copies",
            "Turn copies",
            FieldType::Boolean,
            "Turns each copy with its place; otherwise all face the way the original does.",
        )
        .or(Preset::Boolean(true)),
        JOIN,
    ],
};

static MIRROR: FeatureDef = FeatureDef {
    kind: FeatureKind::Mirror,
    title: "Mirror",
    summary: "Repeats features or bodies on the other side of a plane.",
    fields: &[
        COPY_OF,
        COPIED_FEATURES,
        COPIED_BODIES,
        one("plane", "Plane", PLANES, "The plane to mirror in."),
        JOIN,
    ],
};

static BOOLEAN: FeatureDef = FeatureDef {
    kind: FeatureKind::Boolean,
    title: "Boolean",
    summary: "Combines bodies into one.",
    fields: &[
        choice(
            "operation",
            "Operation",
            &[
                opt("union", "Joins the tools to the target."),
                opt("subtract", "Cuts the tools out of the target."),
                opt("intersect", "Keeps what the target and the tools share."),
            ],
            "How the bodies are combined.",
        ),
        one(
            "target",
            "Target",
            &[RefKind::Body],
            "The body that is kept.",
        ),
        some(
            "tools",
            "Tools",
            &[RefKind::Body, RefKind::Component, RefKind::Part],
            1,
            None,
            "The bodies to combine with it. A component of the rocket stands for its shape where it sits in the rocket: x runs aft from the nose tip along the axis, so draw what it is to meet there. Another part, or an imported body by its id, stands for its shape laid over this part's coordinates: a part at its own default values, a body where its file has it.",
        ),
        switch(
            "keep_tools",
            "Keep tools",
            "Leaves the tool bodies in the part as well.",
        ),
    ],
};

static PLANE: FeatureDef = FeatureDef {
    kind: FeatureKind::Plane,
    title: "Plane",
    summary: "A flat plane for sketches, mirrors and extents.",
    fields: &[
        choice(
            "by",
            "Made by",
            &[
                opt("offset", "Parallel to a plane or flat face."),
                opt("points", "Through three points."),
                opt("face", "On a flat face."),
            ],
            "What fixes the plane.",
        ),
        one("base", "Base", PLANES, "The plane it is parallel to.").when(&[is("by", &["offset"])]),
        length(
            "offset",
            "Offset",
            "The distance along the base's normal; less than zero goes the other way.",
        )
        .when(&[is("by", &["offset"])]),
        some(
            "points",
            "Points",
            POSITIONS,
            3,
            Some(3),
            "The origin, a point on the x axis, and a point on the side y points to.",
        )
        .when(&[is("by", &["points"])]),
        one(
            "face",
            "Face",
            &[RefKind::Face],
            "The flat face it lies on.",
        )
        .when(&[is("by", &["face"])]),
        switch("flip", "Flip", "Turns the normal and the x axis around."),
    ],
};

static AXIS: FeatureDef = FeatureDef {
    kind: FeatureKind::Axis,
    title: "Axis",
    summary: "A straight line to turn about, step along or drill along.",
    fields: &[
        choice(
            "by",
            "Made by",
            &[
                opt("line", "Along a straight edge or sketch line."),
                opt("round_face", "The middle line of a round face."),
                opt("two_points", "Through two points."),
                opt("normal", "Square to a plane, through a point."),
            ],
            "What fixes the axis.",
        ),
        one(
            "line",
            "Line",
            &[RefKind::Edge, RefKind::SketchCurve],
            "The straight edge or sketch line.",
        )
        .when(&[is("by", &["line"])]),
        one(
            "face",
            "Face",
            &[RefKind::Face],
            "A cylinder, cone or other face with a middle line.",
        )
        .when(&[is("by", &["round_face"])]),
        some(
            "points",
            "Points",
            POSITIONS,
            2,
            Some(2),
            "The two points; the axis runs from the first to the second.",
        )
        .when(&[is("by", &["two_points"])]),
        one("plane", "Plane", PLANES, "The plane it is square to.").when(&[is("by", &["normal"])]),
        one(
            "through",
            "Through",
            POSITIONS,
            "The point it passes through.",
        )
        .or(Preset::Reference(RefKind::Point, "origin"))
        .when(&[is("by", &["normal"])]),
        switch("flip", "Flip", "Runs the other way."),
    ],
};

static POINT: FeatureDef = FeatureDef {
    kind: FeatureKind::Point,
    title: "Point",
    summary: "A position, given from another one.",
    fields: &[
        one(
            "from",
            "From",
            POSITIONS,
            "What it is measured from: a round edge or face gives its centre, a straight edge its middle, a flat face the middle of its area.",
        )
        .or(Preset::Reference(RefKind::Point, "origin")),
        length("x", "X", "Distance along the part's X axis, or the frame's when measured from one.")
            .or(Preset::Quantity("0 mm")),
        length("y", "Y", "Distance along Y.").or(Preset::Quantity("0 mm")),
        length("z", "Z", "Distance along Z.").or(Preset::Quantity("0 mm")),
    ],
};

static MATE_FRAME: FeatureDef = FeatureDef {
    kind: FeatureKind::MateFrame,
    title: "Mate frame",
    summary: "A named origin with axes, for placing the part in the rocket and other parts on it.",
    fields: &[
        one(
            "origin",
            "Origin",
            &[
                RefKind::Face,
                RefKind::Edge,
                RefKind::Vertex,
                RefKind::Point,
                RefKind::SketchPoint,
                RefKind::Axis,
                RefKind::Frame,
            ],
            "Where the frame sits: a round edge or face gives its centre, a flat face the middle of its area, an axis the point nearest the part's origin.",
        ),
        choice(
            "z_from",
            "Z axis from",
            &[
                opt(
                    "origin",
                    "What the frame sits on: a face's normal, a line's direction, the part's Z for a point.",
                ),
                opt("reference", "Another reference."),
            ],
            "What the frame's z axis follows.",
        ),
        one("z", "Z axis", AXES, "The line the z axis runs along.")
            .when(&[is("z_from", &["reference"])]),
        choice(
            "x_from",
            "X axis from",
            &[
                opt(
                    "part",
                    "The part's X axis, or its Y axis where z runs along X, squared to z.",
                ),
                opt("reference", "Another reference, squared to z."),
            ],
            "What the frame's x axis follows.",
        ),
        one("x", "X axis", AXES, "The line the x axis runs along.")
            .when(&[is("x_from", &["reference"])]),
        switch("flip", "Flip", "Turns the z axis around, keeping x."),
        angle("turn", "Turn", "Turns the frame about its z axis.").or(Preset::Quantity("0 deg")),
        length(
            "offset_x",
            "Offset X",
            "Moves the origin along the frame's x axis.",
        )
        .or(Preset::Quantity("0 mm")),
        length(
            "offset_y",
            "Offset Y",
            "Moves the origin along the frame's y axis.",
        )
        .or(Preset::Quantity("0 mm")),
        length(
            "offset_z",
            "Offset Z",
            "Moves the origin along the frame's z axis.",
        )
        .or(Preset::Quantity("0 mm")),
    ],
};
