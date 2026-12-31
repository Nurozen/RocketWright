//! The rows of the kinds that lean, thicken and move faces, cut threads, put
//! outlines on a face and wind a shape around an axis.

use super::{
    FeatureDef, FeatureKind, OVERFLOW, PLANES, RefKind, TANGENT_CHAIN, angle, is, length, one,
    some, switch,
};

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
