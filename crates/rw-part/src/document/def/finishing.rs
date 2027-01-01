//! The rows of the kinds that lean, thicken and move faces, cut threads, put
//! outlines on a face and wind a shape around an axis.

use super::shaping::OTHER_BODIES;
use super::{
    AXES, FeatureDef, FeatureKind, FieldDef, FieldType, OPERATION, OVERFLOW, PLANES, PROFILES,
    Preset, QuantityKind, RefKind, TANGENT_CHAIN, angle, choice, is, length, one, opt, quantity,
    some, switch,
};

/// The most turns a modelled thread has. A rebuild has 30 s, and this many of M6
/// take 13 s on a machine with some other work, nearly all of it the kernel's; a
/// hundred take 35 s.
pub const MAX_THREAD_TURNS: f64 = 60.0;
/// The most turns of a helix.
pub const MAX_HELIX_TURNS: f64 = 100.0;

pub static DRAFT: FeatureDef = FeatureDef {
    kind: FeatureKind::Draft,
    title: "Draft",
    summary: "Leans faces of a body, as a mould or a die needs them.",
    fields: &[
        some(
            "faces",
            "Faces",
            &[RefKind::Face],
            1,
            None,
            "The faces to lean, all of one body.",
        ),
        one(
            "neutral",
            "Neutral plane",
            PLANES,
            "Each face turns about the line it meets this plane in, so there the body keeps its size.",
        ),
        angle("angle", "Angle", "How far the faces lean.")
            .above(0.0)
            .below(90.0),
        switch(
            "flip",
            "Flip direction",
            "Leans the faces outward. Otherwise the body gets narrower the way the plane's normal points.",
        ),
    ],
};

pub static VARIABLE_FILLET: FeatureDef = FeatureDef {
    kind: FeatureKind::VariableFillet,
    title: "Variable fillet",
    summary: "Rounds edges with a radius that goes evenly from one size to another along each.",
    fields: &[
        some(
            "edges",
            "Edges",
            &[RefKind::Edge],
            1,
            None,
            "The edges to round, all of one body.",
        ),
        length("radius", "Radius", "The radius at the start.").above(0.0),
        length("end_radius", "End radius", "The radius at the other end.").above(0.0),
        one(
            "start",
            "Start",
            &[RefKind::Vertex],
            "A corner at the end where the first radius is. Of several edges, each starts at its end nearest to it.",
        ),
        TANGENT_CHAIN,
        OVERFLOW,
    ],
};

pub static THICKEN: FeatureDef = FeatureDef {
    kind: FeatureKind::Thicken,
    title: "Thicken",
    summary: "Makes a wall of one thickness along drawn curves, or a layer on faces of a body.",
    fields: &[
        choice(
            "of",
            "Thicken",
            &[
                opt("curves", "Curves of a sketch, drawn out along its normal."),
                opt("faces", "Faces of a body, which stays as it is."),
            ],
            "What gets a thickness.",
        ),
        some(
            "curves",
            "Curves",
            &[RefKind::SketchCurve],
            1,
            None,
            "Curves of one sketch that follow each other. They need not close.",
        )
        .when(&[is("of", &["curves"])]),
        length(
            "height",
            "Height",
            "How far the wall goes from the sketch, forward.",
        )
        .above(0.0)
        .when(&[is("of", &["curves"])]),
        switch(
            "flip",
            "Flip direction",
            "Goes backward from the sketch instead of forward.",
        )
        .when(&[is("of", &["curves"])]),
        some(
            "faces",
            "Faces",
            &[RefKind::Face],
            1,
            None,
            "The faces to put the layer on, all of one body.",
        )
        .when(&[is("of", &["faces"])]),
        length("thickness", "Thickness", "How thick it is.").above(0.0),
        choice(
            "side",
            "Side",
            &[
                opt(
                    "right",
                    "To the right of the first curve, seen from its start with the sketch's normal up; outside the body.",
                ),
                opt("left", "To the left of it; inside the body."),
                opt("both", "Half the thickness to each side."),
            ],
            "Where the thickness goes.",
        ),
        OPERATION,
        OTHER_BODIES,
    ],
};

pub static OFFSET_FACE: FeatureDef = FeatureDef {
    kind: FeatureKind::OffsetFace,
    title: "Offset face",
    summary: "Moves faces of a body in or out; the faces around them follow.",
    fields: &[
        some(
            "faces",
            "Faces",
            &[RefKind::Face],
            1,
            None,
            "The faces to move, all of one body.",
        ),
        length(
            "distance",
            "Distance",
            "How far out of the material they move; less than zero moves them in.",
        ),
    ],
};

pub static THREAD: FeatureDef = FeatureDef {
    kind: FeatureKind::Thread,
    title: "Thread",
    summary: "Cuts a real screw thread into a rod or a hole, for printing: slow, 60 turns at most. With `style` cosmetic the shape stays as it is and the thread's size, pitch and length travel with the part, for a tap, a die or a long rod.",
    fields: &[
        one(
            "face",
            "Face",
            &[RefKind::Face],
            "The side of a rod, or the wall of a hole. It is set to the thread's own size: draw a rod as thick as the thread's name says, and a hole as wide as its tapping drill.",
        ),
        FieldDef::new(
            "size",
            "Size",
            FieldType::Text,
            "`M6`, `M8x1`, or an inch size as `1/4-20 UNC`.",
        ),
        choice(
            "style",
            "Style",
            &[
                opt("modelled", "Cuts every turn, so that it can be printed."),
                opt(
                    "cosmetic",
                    "Cuts nothing: the part's outline and the report of an export say what thread goes there.",
                ),
            ],
            "Whether the turns are in the shape.",
        ),
        switch("left_handed", "Left-handed", "Turns the other way."),
        choice(
            "extent",
            "Extent",
            &[
                opt("full", "The whole face."),
                opt("length", "A length from one end of it."),
            ],
            "How far the thread goes.",
        ),
        length("length", "Length", "The threaded length.")
            .above(0.0)
            .when(&[is("extent", &["length"])]),
        one(
            "from",
            "From",
            &[RefKind::Edge, RefKind::Vertex],
            "The edge at the end the thread starts from.",
        )
        .when(&[is("extent", &["length"])]),
        length(
            "clearance",
            "Clearance",
            "How far the thread's surface is moved into the material, so that two printed parts turn: 0.1 to 0.2 mm on each.",
        )
        .or(Preset::Quantity("0 mm"))
        .at_least(0.0)
        .when(&[is("style", &["modelled"])]),
        switch(
            "chamfer",
            "Chamfer ends",
            "Cuts the free ends of the thread off at an angle, so that it starts easily.",
        )
        .when(&[is("style", &["modelled"])]),
    ],
};

pub static EMBOSS: FeatureDef = FeatureDef {
    kind: FeatureKind::Emboss,
    title: "Emboss",
    summary: "Raises text and other closed outlines of a sketch on a face, or engraves them. On a round face they are wrapped around it.",
    fields: &[
        PROFILES,
        one(
            "on",
            "Face",
            &[RefKind::Face],
            "The face they go on. The sketch lies on it, or for a round face on a plane that touches it; the outlines stay inside the face.",
        ),
        choice(
            "effect",
            "Effect",
            &[
                opt("raise", "Adds the outlines to the face."),
                opt("engrave", "Cuts them into it."),
            ],
            "Whether they stand out.",
        ),
        length("depth", "Depth", "How high they stand, or how deep.").above(0.0),
    ],
};

pub static HELIX: FeatureDef = FeatureDef {
    kind: FeatureKind::Helix,
    title: "Helix",
    summary: "Winds a region of a sketch around an axis into a solid: a spring, a groove or a coarse thread.",
    fields: &[
        FieldDef {
            summary: "One closed region without holes, in a plane the axis lies in: the section of the wire as a cut along the axis shows it.",
            ..PROFILES
        },
        one(
            "axis",
            "Axis",
            AXES,
            "The line to wind around; it lies in the sketch's plane and does not cross the region.",
        ),
        length(
            "pitch",
            "Pitch",
            "How far it climbs along the axis in one turn.",
        )
        .above(0.0),
        quantity(
            "turns",
            "Turns",
            QuantityKind::Ratio,
            "How often it goes around; parts of a turn count.",
        )
        .above(0.0)
        .at_most(MAX_HELIX_TURNS),
        switch(
            "left_handed",
            "Left-handed",
            "Winds the other way, against a usual screw.",
        ),
        switch(
            "flip",
            "Flip direction",
            "Climbs against the axis instead of along it.",
        ),
        OPERATION,
        OTHER_BODIES,
    ],
};
