//! The one error type of the solid layer. An export either gives a complete,
//! checked solid or one of these, naming the tree node and the component that
//! failed; there is no partial result (R1.3).

use std::fmt;

use serde::{Deserialize, Serialize};

/// What went wrong, as a stable category a caller can branch on. The message
/// carries the detail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SolidErrorKind {
    /// The code path is declared but not built yet.
    NotImplemented,
    /// The request names a component id the model does not have.
    UnknownComponent,
    /// The component's kind cannot be exported, or its solid has no volume.
    NotExportable,
    /// The component has a solid, but a cut only touches one of its surfaces
    /// along a line, which leaves a wall of no thickness. Unlike
    /// [`SolidErrorKind::NotExportable`] it is never a reason to leave the
    /// part out of a set: the user expects the part.
    ZeroThickness,
    /// An option is outside its range (tolerance, slot clearance, bed), or
    /// the selection is empty where ids are required.
    InvalidRequest,
    /// The format cannot hold this part or this selection: DXF or SVG of a
    /// part that is not flat, or a whole-rocket request in a part-only format.
    WrongFormat,
    /// The format is known but this build does not write it yet.
    FormatUnavailable,
    /// STEP was asked of a build without the STEP backend.
    StepUnavailable,
    /// The tree is malformed: an open contour, a loft whose sections do not
    /// match, a transform that is not rigid, an empty boolean.
    InvalidTree,
    /// The kernel reported a status other than success for an operand or a
    /// result.
    Kernel,
    /// The kernel panicked; the session boundary caught it.
    KernelPanic,
    /// The finished solid failed RocketWright's own check: an edge that is
    /// not shared by exactly two triangles, a degenerate triangle, or a
    /// volume that is not positive.
    CheckFailed,
    /// Parts asked to merge share no volume (they touch along a line or at a
    /// point), so they cannot be one solid.
    NoSharedVolume,
    /// The model or the chosen format has no answer for this shape: a cut
    /// inside a cut, an outline with a hole through its edge, a loft past the
    /// subdivision limit, or the B-rep backend given an imported mesh. The
    /// message says what to change.
    Unsupported,
    /// The B-rep kernel failed to build, check, measure, write or read back
    /// a solid.
    Brep,
}

/// A failed export step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SolidError {
    pub kind: SolidErrorKind,
    /// The id of the tree node that failed, when one did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
    /// The id of the component the failure belongs to, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component: Option<String>,
    /// One sentence for the user, without the node or component (the
    /// `Display` form adds them).
    pub message: String,
}

impl SolidError {
    /// An error of `kind` with no node or component yet.
    /// cite: n/a constructor, no physics
    #[must_use]
    pub fn new(kind: SolidErrorKind, message: impl Into<String>) -> SolidError {
        SolidError {
            kind,
            node: None,
            component: None,
            message: message.into(),
        }
    }

    /// The error every declared but unbuilt path returns; `what` names the
    /// path (`mesh::evaluate`).
    /// cite: n/a constructor, no physics
    #[must_use]
    pub fn not_implemented(what: &str) -> SolidError {
        SolidError::new(
            SolidErrorKind::NotImplemented,
            format!("{what} is not implemented yet"),
        )
    }

    /// Names the tree node that failed.
    /// cite: n/a builder, no physics
    #[must_use]
    pub fn at_node(mut self, node: impl Into<String>) -> SolidError {
        self.node = Some(node.into());
        self
    }

    /// Names the component the failure belongs to.
    /// cite: n/a builder, no physics
    #[must_use]
    pub fn for_component(mut self, component: impl Into<String>) -> SolidError {
        self.component = Some(component.into());
        self
    }

    /// Fills the node and component from a tree node, keeping any that are
    /// already set (the innermost failing node wins).
    /// cite: n/a builder, no physics
    #[must_use]
    pub fn in_node(mut self, node: &crate::tree::Node) -> SolidError {
        if self.node.is_none() {
            self.node = Some(node.id.clone());
        }
        if self.component.is_none() {
            self.component.clone_from(&node.source);
        }
        self
    }

    /// True when the failure is in one of the part's cuts: its node is the
    /// difference `<part>/cut` or under it (see `produce::cut::cut_children`).
    /// A [`SolidErrorKind::NotExportable`] error there means a cut has no
    /// solid or takes all of the part, which has one, so the part is refused
    /// rather than left out.
    /// cite: n/a error classification, no physics
    #[must_use]
    pub fn in_cut(&self) -> bool {
        self.node
            .as_deref()
            .is_some_and(|n| n.contains("/cut/") || n.ends_with("/cut"))
    }
}

impl fmt::Display for SolidError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (&self.component, &self.node) {
            (Some(c), Some(n)) if n != c => write!(f, "{c} (node {n}): {}", self.message),
            (Some(c), _) => write!(f, "{c}: {}", self.message),
            (None, Some(n)) => write!(f, "node {n}: {}", self.message),
            (None, None) => f.write_str(&self.message),
        }
    }
}

impl std::error::Error for SolidError {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{Node, Op};

    #[test]
    fn error_display_names_component_and_node() {
        let e = SolidError::new(SolidErrorKind::Kernel, "the union failed");
        assert_eq!(e.to_string(), "the union failed");
        assert_eq!(
            e.clone().at_node("body/slot/fins-2").to_string(),
            "node body/slot/fins-2: the union failed"
        );
        assert_eq!(
            e.clone().for_component("body").to_string(),
            "body: the union failed"
        );
        assert_eq!(
            e.clone()
                .for_component("body")
                .at_node("body/slot/fins-2")
                .to_string(),
            "body (node body/slot/fins-2): the union failed"
        );
        assert_eq!(
            e.for_component("body").at_node("body").to_string(),
            "body: the union failed"
        );
    }

    #[test]
    fn error_in_node_keeps_the_innermost() {
        let inner = Node::new("body/slot/fins-2", Some("fins"), Op::Union(vec![]));
        let outer = Node::new("body", Some("body"), Op::Union(vec![]));
        let e = SolidError::new(SolidErrorKind::InvalidTree, "an empty union")
            .in_node(&inner)
            .in_node(&outer);
        assert_eq!(e.node.as_deref(), Some("body/slot/fins-2"));
        assert_eq!(e.component.as_deref(), Some("fins"));
        // A node without a source leaves the component for an outer node.
        let anon = Node::new("tmp", None, Op::Union(vec![]));
        let e = SolidError::new(SolidErrorKind::InvalidTree, "an empty union")
            .in_node(&anon)
            .in_node(&outer);
        assert_eq!(e.node.as_deref(), Some("tmp"));
        assert_eq!(e.component.as_deref(), Some("body"));
    }

    #[test]
    fn error_not_implemented_names_the_path() {
        let e = SolidError::not_implemented("mesh::evaluate");
        assert_eq!(e.kind, SolidErrorKind::NotImplemented);
        assert_eq!(e.to_string(), "mesh::evaluate is not implemented yet");
        let json = serde_json::to_string(&e).unwrap();
        assert_eq!(
            json,
            r#"{"kind":"not_implemented","message":"mesh::evaluate is not implemented yet"}"#
        );
        assert_eq!(serde_json::from_str::<SolidError>(&json).unwrap(), e);
    }
}
