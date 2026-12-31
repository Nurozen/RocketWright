//! The rows of the kinds that lean, thicken and move faces, cut threads, put
//! outlines on a face and wind a shape around an axis.

use super::{FeatureDef, FeatureKind, PLANES, RefKind, angle, one, some, switch};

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
