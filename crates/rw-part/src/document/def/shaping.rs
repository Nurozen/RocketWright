//! The rows of the kinds that hollow, sweep, loft, split, move and delete.

use super::{
    AXES, BODIES, FeatureDef, FeatureKind, FieldDef, OPERATION, PLANES, PROFILES, Preset, RefKind,
    angle, choice, is, length, one, opt, some, switch,
};

/// The most sketches a loft goes through: the kernel's own limit.
pub const MAX_SECTIONS: u32 = 50;

pub(super) const OTHER_BODIES: FieldDef =
    BODIES.when(&[is("operation", &["add", "remove", "intersect"])]);

pub static SHELL: FeatureDef = FeatureDef {
    kind: FeatureKind::Shell,
    title: "Shell",
    summary: "Hollows a body out, leaving walls of one thickness.",
    fields: &[
        one("body", "Body", &[RefKind::Body], "The body to hollow out."),
        some(
            "open",
            "Open faces",
            &[RefKind::Face],
            0,
            None,
            "The faces of the body to take away, so that the hollow is open there; an empty list leaves it closed.",
        ),
        length("thickness", "Thickness", "How thick the walls are.").above(0.0),
        choice(
            "side",
            "Side",
            &[
                opt("inside", "The outside of the body stays where it is."),
                opt(
                    "outside",
                    "The body becomes the hollow; the walls go around it.",
                ),
                opt(
                    "both",
                    "Half the thickness to each side of the body's faces.",
                ),
            ],
            "Where the walls lie.",
        ),
    ],
};

pub static SWEEP: FeatureDef = FeatureDef {
    kind: FeatureKind::Sweep,
    title: "Sweep",
    summary: "Runs regions of a sketch along a path into a solid.",
    fields: &[
        PROFILES,
        some(
            "path",
            "Path",
            &[RefKind::SketchCurve],
            1,
            None,
            "Curves that meet end to end, of another sketch or of several; a corner between two is mitred. One end of the path lies in the plane of the profile's sketch.",
        ),
        choice(
            "orientation",
            "Orientation",
            &[
                opt(
                    "follow",
                    "Turns with the path, so that it stays as square to it as it is at the start.",
                ),
                opt("keep", "Stays as it is drawn and only moves."),
            ],
            "How the profile is held on the way.",
        ),
        OPERATION,
        OTHER_BODIES,
    ],
};

pub static LOFT: FeatureDef = FeatureDef {
    kind: FeatureKind::Loft,
    title: "Loft",
    summary: "Blends from one sketch to the next into a solid: straight between two, smoothly through more.",
    fields: &[
        some(
            "sections",
            "Sections",
            &[RefKind::Sketch, RefKind::SketchPoint],
            2,
            Some(MAX_SECTIONS),
            "The sketches to go through, in order, each with one closed outline. The first or the last can be a sketch point instead, where the loft ends in a tip.",
        ),
        OPERATION,
        OTHER_BODIES,
    ],
};

pub static SPLIT: FeatureDef = FeatureDef {
    kind: FeatureKind::Split,
    title: "Split",
    summary: "Cuts a body in two along a plane and keeps both sides, each as a body.",
    fields: &[
        one("body", "Body", &[RefKind::Body], "The body to cut."),
        one("plane", "Plane", PLANES, "The plane to cut along."),
    ],
};

pub static TRANSFORM: FeatureDef = FeatureDef {
    kind: FeatureKind::Transform,
    title: "Transform",
    summary: "Turns bodies about a line, then moves them. Sketches, planes and frames stay where they are.",
    fields: &[
        some(
            "bodies",
            "Bodies",
            &[RefKind::Body, RefKind::Part],
            1,
            None,
            "The bodies to move. Another part, or an imported body by its id, is placed here as a body of its own: a copy, of a part at its default values, turned and moved from where it lies in its own coordinates.",
        ),
        switch(
            "rotate",
            "Rotate",
            "Turns the bodies about a line, before they are moved.",
        ),
        one("axis", "Axis", AXES, "The line to turn about.").when(&[is("rotate", &["true"])]),
        angle(
            "angle",
            "Angle",
            "How far to turn, counter-clockwise seen against the axis.",
        )
        .when(&[is("rotate", &["true"])]),
        length("x", "X", "How far to move along the part's X axis.").or(Preset::Quantity("0 mm")),
        length("y", "Y", "How far to move along Y.").or(Preset::Quantity("0 mm")),
        length("z", "Z", "How far to move along Z.").or(Preset::Quantity("0 mm")),
        switch(
            "copy",
            "Copy",
            "Leaves the bodies where they are and moves a copy of each.",
        ),
    ],
};

pub static DELETE_BODY: FeatureDef = FeatureDef {
    kind: FeatureKind::DeleteBody,
    title: "Delete body",
    summary: "Takes whole bodies out of the part.",
    fields: &[some(
        "bodies",
        "Bodies",
        &[RefKind::Body],
        1,
        None,
        "The bodies to take out.",
    )],
};
