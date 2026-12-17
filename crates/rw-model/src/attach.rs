//! Tree derivation from `attach` (R2.4, gaps §4.3).
//!
//! `attach = { to = "<id>.<anchor>", at = "<anchor>" }` places a component's
//! own anchor `at` on the target's anchor. The tree is derived, never written:
//!
//! - `to` names an `inner` anchor of a container (`body.inner`): the child sits
//!   inside the target (containment `inner`).
//! - `to` names the `outer` anchor of a body component: the child sits on its
//!   surface (containment `surface`).
//! - any other anchor (`aft`, `fore`, `mid`, `root_te`, `motor_retainer`, ...)
//!   is positional. On a body-chain target the target becomes the parent; on
//!   any other target (a ring placed against an inner tube's `fore`) the child
//!   becomes the target's sibling. The containment is the child type's
//!   natural kind ([`natural_kind`]).
//!
//! The pair (parent type, child type, containment) must be in the rule table
//! ([`crate::containment`]), else `RW-E030`.
//!
//! One pair is resolved outside the table (D10): a `cut = true` component
//! whose `to` names any anchor of a centering ring, bulkhead or engine block
//! takes that part as its parent with `inner` containment, so mass, the cut
//! preview and the part export all remove the hole from the ring and not from
//! the tube around it. It applies to the kinds the `inner` rule allows inside
//! a body tube, to a cutter that gives its own `od` when its kind would take
//! it from the parent's bore (these three parents have none), and to a
//! target that is not a cut itself. Any other cut, and every non-cut child,
//! resolves as above, so a project written before D10 resolves as it did:
//!
//! - a ring cut with no `od` stays in the tube around the ring and takes the
//!   tube's bore, as it always did;
//! - a second cut placed against a ring cut's anchor lands in the ring with
//!   it; a part that is not a cut (or a cut with no `od`), placed there,
//!   resolves as if the ring cut were where it was before D10 (the ring's
//!   sibling in the tube);
//! - the ring gains a child, so the cut follows the ring in tree order and
//!   falls under the ring's subtree override.

use std::collections::BTreeMap;

use crate::anchors::{default_at, type_has_anchor};
use crate::containment::{BODY, CONTAINERS, allowed, can_be_root, natural_kind, parents_of};
use crate::diag::{self, Diagnostic};
use crate::types::{AnchorKind, Component, ComponentKind, ComponentType, anchor_kind};

/// One component's place in the tree.
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub id: String,
    pub ty: ComponentType,
    pub parent: Option<String>,
    pub containment: AnchorKind,
    /// `(target id, target anchor)` when the attach resolved.
    pub target: Option<(String, String)>,
    /// Own anchor placed on the target (explicit or mirrored default).
    pub at: Option<String>,
}

/// The derived tree.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tree {
    pub nodes: BTreeMap<String, Node>,
    /// Targets before the components attached to them (placement order).
    pub order: Vec<String>,
    /// The first body component, then any orphans (with `RW-E050`/`RW-E054`).
    pub roots: Vec<String>,
}

impl Tree {
    /// Children of `id`, unsorted (callers sort by station).
    pub fn children(&self, id: &str) -> Vec<&str> {
        self.nodes
            .values()
            .filter(|n| n.parent.as_deref() == Some(id))
            .map(|n| n.id.as_str())
            .collect()
    }
}

/// Solid parts that may parent a `cut` child attached to them (D10). They
/// are not containers: nothing else may sit in them.
const CUT_PARENTS: &[ComponentType] = &[
    ComponentType::CenteringRing,
    ComponentType::Bulkhead,
    ComponentType::EngineBlock,
];

/// True for a component whose `od` is left to default from its parent's
/// bore: a centering ring, bulkhead or engine block with no `od`.
fn od_from_bore(kind: &ComponentKind) -> bool {
    match kind {
        ComponentKind::CenteringRing(c) => c.od.is_none(),
        ComponentKind::Bulkhead(c) => c.od.is_none(),
        ComponentKind::EngineBlock(c) => c.od.is_none(),
        _ => false,
    }
}

fn names(ts: &[ComponentType]) -> String {
    ts.iter().map(|t| t.name()).collect::<Vec<_>>().join(", ")
}

/// Derives the tree from the components' `attach` tables.
pub fn derive(components: &BTreeMap<String, Component>, diags: &mut Vec<Diagnostic>) -> Tree {
    let mut tree = Tree::default();
    let mut targets: BTreeMap<&str, (String, String)> = BTreeMap::new();
    let mut unattached: Vec<&str> = Vec::new();

    for (id, c) in components {
        let ty = c.kind.component_type();
        let ptr = format!("/c/{id}/attach");
        let Some(att) = &c.attach else {
            unattached.push(id);
            continue;
        };
        let Some((tid, tanchor)) = att.to.split_once('.') else {
            diags.push(
                Diagnostic::new(
                    diag::E_ATTACH_TARGET,
                    format!("{ptr}/to"),
                    format!("`{}` is not `<id>.<anchor>`", att.to),
                )
                .with_hint("write e.g. `to = \"body.aft\"`"),
            );
            unattached.push(id);
            continue;
        };
        let Some(target) = components.get(tid) else {
            diags.push(
                Diagnostic::new(
                    diag::E_ATTACH_TARGET,
                    format!("{ptr}/to"),
                    format!("`{id}` attaches to `{tid}`, which does not exist"),
                )
                .with_hint("use the id of an existing component (`[c.<id>]`)"),
            );
            unattached.push(id);
            continue;
        };
        let tty = target.kind.component_type();
        if !type_has_anchor(tty, tanchor) {
            diags.push(
                Diagnostic::new(
                    diag::E_ATTACH_ANCHOR,
                    format!("{ptr}/to"),
                    format!("a {} has no anchor `{tanchor}`", tty.name()),
                )
                .with_hint(format!(
                    "anchors of {}: {}",
                    tty.name(),
                    tty.anchors().join(", ")
                )),
            );
            unattached.push(id);
            continue;
        }
        let at = match &att.at {
            Some(a) if type_has_anchor(ty, a) => a.clone(),
            Some(a) => {
                diags.push(
                    Diagnostic::new(
                        diag::E_ATTACH_AT,
                        format!("{ptr}/at"),
                        format!("a {} has no anchor `{a}`", ty.name()),
                    )
                    .with_hint(format!(
                        "anchors of {}: {}",
                        ty.name(),
                        ty.anchors().join(", ")
                    )),
                );
                default_at(tanchor, ty).to_string()
            }
            None => default_at(tanchor, ty).to_string(),
        };
        targets.insert(id, (tid.to_string(), tanchor.to_string()));
        tree.nodes.insert(
            id.clone(),
            Node {
                id: id.clone(),
                ty,
                parent: None,
                containment: natural_kind(ty),
                target: Some((tid.to_string(), tanchor.to_string())),
                at: Some(at),
            },
        );
    }

    // Placement order (targets first) and attach cycles.
    #[derive(Clone, Copy, PartialEq)]
    enum Mark {
        Visiting,
        Done,
    }
    let mut marks: BTreeMap<&str, Mark> = BTreeMap::new();
    let mut in_cycle: Vec<String> = Vec::new();
    for start in components.keys() {
        let mut path: Vec<&str> = Vec::new();
        let mut cur = start.as_str();
        loop {
            match marks.get(cur) {
                Some(Mark::Done) => break,
                Some(Mark::Visiting) => {
                    let pos = path.iter().position(|p| *p == cur).unwrap_or(0);
                    in_cycle.extend(path[pos..].iter().map(|s| s.to_string()));
                    break;
                }
                None => {}
            }
            marks.insert(cur, Mark::Visiting);
            path.push(cur);
            match targets.get(cur) {
                Some((t, _)) => cur = t.as_str(),
                None => break,
            }
        }
        for p in path.iter().rev() {
            marks.insert(p, Mark::Done);
            if !in_cycle.iter().any(|c| c == p) && !tree.order.iter().any(|o| o == p) {
                tree.order.push(p.to_string());
            }
        }
    }
    in_cycle.sort();
    in_cycle.dedup();
    for id in &in_cycle {
        diags.push(
            Diagnostic::new(
                diag::E_ATTACH_CYCLE,
                format!("/c/{id}/attach/to"),
                format!("`{id}` attaches into a cycle: {}", in_cycle.join(", ")),
            )
            .with_hint("attach one of these to a body component instead"),
        );
        if let Some(n) = tree.nodes.get_mut(id) {
            n.target = None;
            n.at = None;
        }
    }
    // Cycle members become orphans; they are placed first.
    tree.order.splice(0..0, in_cycle.iter().cloned());

    // Roots: the first body component, then orphans.
    let primary = unattached
        .iter()
        .copied()
        .filter(|id| {
            components[*id].attach.is_none() && can_be_root(components[*id].kind.component_type())
        })
        .min_by_key(|id| {
            (
                components[*id].kind.component_type() != ComponentType::NoseCone,
                *id,
            )
        });
    let primary = primary.or_else(|| {
        unattached
            .iter()
            .copied()
            .find(|id| components[*id].attach.is_none())
    });
    for id in unattached.iter().copied() {
        let ty = components[id].kind.component_type();
        tree.nodes.entry(id.to_string()).or_insert_with(|| Node {
            id: id.to_string(),
            ty,
            parent: None,
            containment: natural_kind(ty),
            target: None,
            at: None,
        });
        if Some(id) == primary {
            if !can_be_root(ty) {
                diags.push(
                    Diagnostic::new(
                        diag::E_INVALID_PARENT,
                        format!("/c/{id}"),
                        format!(
                            "the first component is a {}, not a body component",
                            ty.name()
                        ),
                    )
                    .with_hint(format!("start the rocket with one of: {}", names(BODY))),
                );
            }
            if let Some(n) = tree.nodes.get_mut(id) {
                n.containment = AnchorKind::Axial;
            }
            continue;
        }
        let has_attach = components[id].attach.is_some();
        if !has_attach {
            diags.push(
                Diagnostic::new(
                    diag::E_ATTACH_MISSING,
                    format!("/c/{id}"),
                    format!("`{id}` has no `attach`; only the first body component may omit it"),
                )
                .with_hint("add e.g. `attach = { to = \"<body>.aft\" }`"),
            );
        }
    }
    if let Some(p) = primary {
        tree.roots.push(p.to_string());
    }
    for id in &unattached {
        if Some(*id) != primary {
            tree.roots.push(id.to_string());
        }
    }
    for id in &in_cycle {
        tree.roots.push(id.clone());
    }

    // Parents and containment, targets first.
    let order = tree.order.clone();
    // The parent and containment every cut would have had without D10,
    // whether D10 named its parent directly or it took a D10 cut's parent
    // through a chain of cuts: a part that is not a cut (or a cut that D10
    // leaves out, with no `od`), placed against any such cut's anchor,
    // resolves through these, as it would without D10.
    let mut plain: BTreeMap<String, (Option<String>, AnchorKind)> = BTreeMap::new();
    for id in &order {
        let Some((tid, tanchor)) = tree.nodes[id].target.clone() else {
            continue;
        };
        let ty = tree.nodes[id].ty;
        let mut tnode = tree.nodes[&tid].clone();
        let mut plain_tnode = tnode.clone();
        if let Some((p, k)) = plain.get(&tid) {
            plain_tnode.parent.clone_from(p);
            plain_tnode.containment = *k;
        }
        if !components[id].cut || od_from_bore(&components[id].kind) {
            tnode = plain_tnode.clone();
        }
        let akind = anchor_kind(&tanchor);
        // D10: a cut names the ring, bulkhead or engine block it removes
        // material from. A target that is itself a cut is only a position
        // reference and resolves by the rules below. A cut whose `od` would
        // come from its parent's bore resolves by those rules too: these
        // parents have no bore.
        let cuts_solid = |pid: &str, pty: ComponentType| {
            components[id].cut
                && CUT_PARENTS.contains(&pty)
                && !components[pid].cut
                && !od_from_bore(&components[id].kind)
                && allowed(ComponentType::BodyTube, ty, AnchorKind::Inner)
        };
        let d10 = cuts_solid(&tid, tnode.ty);
        // The rules other than D10.
        let rules = |tnode: &Node| {
            if akind == AnchorKind::Inner && CONTAINERS.contains(&tnode.ty) {
                (tid.clone(), AnchorKind::Inner)
            } else if akind == AnchorKind::Surface && BODY.contains(&tnode.ty) {
                (tid.clone(), AnchorKind::Surface)
            } else if tnode.containment == AnchorKind::Axial || tnode.parent.is_none() {
                (tid.clone(), natural_kind(ty))
            } else {
                (
                    tnode.parent.clone().unwrap_or(tid.clone()),
                    natural_kind(ty),
                )
            }
        };
        if components[id].cut {
            let (p, k) = rules(&plain_tnode);
            plain.insert(id.clone(), (Some(p), k));
        }
        let (parent, kind) = if d10 {
            (tid.clone(), AnchorKind::Inner)
        } else {
            rules(&tnode)
        };
        let pty = tree.nodes[&parent].ty;
        // The cut pair is not in the rule table, which lists what may sit
        // inside a tube. A cut placed against another cut's anchor lands in
        // the same solid as that cut's sibling and passes the same way.
        if !cuts_solid(&parent, pty) && !allowed(pty, ty, kind) {
            let ok = parents_of(ty, kind);
            let hint = if ok.is_empty() {
                format!(
                    "a {} cannot be placed by a {tanchor} anchor; attach it to a valid parent's anchor",
                    ty.name()
                )
            } else {
                format!("attach it to one of: {}", names(&ok))
            };
            diags.push(
                Diagnostic::new(
                    diag::E_INVALID_PARENT,
                    format!("/c/{id}/attach/to"),
                    format!(
                        "a {} cannot sit in a {} ({} containment)",
                        ty.name(),
                        pty.name(),
                        match kind {
                            AnchorKind::Axial => "axial",
                            AnchorKind::Inner => "inner",
                            AnchorKind::Surface => "surface",
                        }
                    ),
                )
                .with_hint(hint),
            );
        }
        let n = tree.nodes.get_mut(id).expect("node");
        n.parent = Some(parent);
        n.containment = kind;
    }
    tree
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn comps(v: serde_json::Value) -> BTreeMap<String, Component> {
        serde_json::from_value(v).unwrap()
    }

    fn tube(attach: Option<&str>) -> serde_json::Value {
        let mut t = json!({"type": "body_tube", "length": "100 mm", "od": "54 mm"});
        if let Some(a) = attach {
            t["attach"] = json!({"to": a});
        }
        t
    }

    #[test]
    fn derives_parents_and_containment() {
        let c = comps(json!({
            "nose": {"type": "nose_cone", "shape": "ogive", "length": "200 mm", "od": "54 mm"},
            "body": tube(Some("nose.base")),
            "mount": {"type": "inner_tube", "attach": {"to": "body.aft", "at": "aft"}, "length": "70 mm", "od": "24 mm"},
            "ring": {"type": "centering_ring", "attach": {"to": "mount.fore"}, "length": "3 mm", "id": "24 mm"},
            "block": {"type": "engine_block", "attach": {"to": "mount.inner"}, "length": "5 mm", "id": "18 mm"},
            "fins": {"type": "trapezoidal_fin_set", "attach": {"to": "body.aft", "at": "root_te"}, "count": 3,
                "root_chord": "60 mm", "tip_chord": "30 mm", "span": "50 mm", "sweep": "30 mm", "thickness": "3 mm"},
            "lug": {"type": "launch_lug", "attach": {"to": "body.outer"}, "length": "30 mm", "od": "5 mm"},
            "chute": {"type": "parachute", "attach": {"to": "body.inner"}, "diameter": "300 mm", "cd": 0.8,
                "packed_length": "40 mm", "packed_diameter": "30 mm"},
        }));
        let mut d = Vec::new();
        let t = derive(&c, &mut d);
        assert!(d.is_empty(), "{d:?}");
        let p = |id: &str| (t.nodes[id].parent.as_deref(), t.nodes[id].containment);
        assert_eq!(p("nose"), (None, AnchorKind::Axial));
        assert_eq!(p("body"), (Some("nose"), AnchorKind::Axial));
        assert_eq!(p("mount"), (Some("body"), AnchorKind::Inner));
        assert_eq!(
            p("ring"),
            (Some("body"), AnchorKind::Inner),
            "sibling placement"
        );
        assert_eq!(p("block"), (Some("mount"), AnchorKind::Inner));
        assert_eq!(p("fins"), (Some("body"), AnchorKind::Surface));
        assert_eq!(p("lug"), (Some("body"), AnchorKind::Surface));
        assert_eq!(p("chute"), (Some("body"), AnchorKind::Inner));
        assert_eq!(t.nodes["ring"].at.as_deref(), Some("aft"));
        assert_eq!(t.roots, vec!["nose"]);
        let pos = |id: &str| t.order.iter().position(|o| o == id).unwrap();
        assert!(
            pos("mount") < pos("ring") && pos("body") < pos("mount") && pos("nose") < pos("body")
        );
    }

    #[test]
    fn diagnoses_bad_attachments() {
        let c = comps(json!({
            "body": tube(None),
            "other": tube(None),
            "a": tube(Some("nope.aft")),
            "b": tube(Some("body.root_le")),
            "c": tube(Some("body.inner")),
            "x": tube(Some("y.aft")),
            "y": tube(Some("x.aft")),
            "z": {"type": "body_tube", "attach": {"to": "body.aft", "at": "tip"}, "length": "1 m", "od": "54 mm"},
        }));
        let mut d = Vec::new();
        let t = derive(&c, &mut d);
        let got: Vec<(&str, &str)> = d
            .iter()
            .map(|x| (x.code.as_str(), x.path.as_deref().unwrap()))
            .collect();
        for want in [
            ("RW-E051", "/c/a/attach/to"),
            ("RW-E052", "/c/b/attach/to"),
            ("RW-E053", "/c/z/attach/at"),
            ("RW-E054", "/c/x/attach/to"),
            ("RW-E054", "/c/y/attach/to"),
            ("RW-E050", "/c/other"),
            ("RW-E030", "/c/c/attach/to"),
        ] {
            assert!(got.contains(&want), "missing {want:?} in {got:?}");
        }
        assert_eq!(t.roots[0], "body");
        assert!(t.roots.contains(&"x".to_string()));
    }

    /// A body with a motor mount and the three solid parts a cut may name.
    fn with_solids(extra: serde_json::Value) -> BTreeMap<String, Component> {
        let mut v = json!({
            "body": tube(None),
            "mount": {"type": "inner_tube", "attach": {"to": "body.aft", "at": "aft"}, "length": "70 mm", "od": "24 mm"},
            "ring": {"type": "centering_ring", "attach": {"to": "mount.fore"}, "length": "3 mm", "id": "24 mm"},
            "plate": {"type": "bulkhead", "attach": {"to": "body.inner"}, "length": "3 mm"},
            "block": {"type": "engine_block", "attach": {"to": "mount.inner"}, "length": "5 mm", "id": "18 mm"},
        });
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        comps(v)
    }

    fn hole(to: &str, cut: bool) -> serde_json::Value {
        json!({"type": "bulkhead", "attach": {"to": to, "at": "fore"}, "cut": cut,
            "length": "3 mm", "od": "6 mm"})
    }

    fn parent_of(t: &Tree, id: &str) -> (Option<String>, AnchorKind) {
        (t.nodes[id].parent.clone(), t.nodes[id].containment)
    }

    /// D10: a cut names the ring, bulkhead or engine block it cuts, by any of
    /// that part's anchors.
    #[test]
    fn a_cut_takes_the_ring_bulkhead_or_engine_block_it_names_as_parent() {
        let c = with_solids(json!({
            "in_ring": hole("ring.fore", true),
            "in_ring_aft": hole("ring.aft", true),
            "in_plate": hole("plate.aft", true),
            "in_block": hole("block.fore", true),
            "wire": {"type": "inner_tube", "attach": {"to": "ring.fore", "at": "fore"}, "cut": true,
                "length": "3 mm", "od": "4 mm"},
        }));
        let mut d = Vec::new();
        let t = derive(&c, &mut d);
        assert!(d.is_empty(), "{d:?}");
        for (id, parent) in [
            ("in_ring", "ring"),
            ("in_ring_aft", "ring"),
            ("in_plate", "plate"),
            ("in_block", "block"),
            ("wire", "ring"),
        ] {
            assert_eq!(
                parent_of(&t, id),
                (Some(parent.to_string()), AnchorKind::Inner),
                "{id}"
            );
        }
        let mut kids = t.children("ring");
        kids.sort();
        assert_eq!(kids, vec!["in_ring", "in_ring_aft", "wire"]);
        let pos = |id: &str| t.order.iter().position(|o| o == id).unwrap();
        assert!(pos("ring") < pos("in_ring"), "the ring is placed first");
        // The parts the cuts name keep their own place.
        assert_eq!(
            parent_of(&t, "ring"),
            (Some("body".to_string()), AnchorKind::Inner)
        );
        assert_eq!(
            parent_of(&t, "block"),
            (Some("mount".to_string()), AnchorKind::Inner)
        );
    }

    /// Without `cut` the same attach resolves as it always has: the part is
    /// the ring's sibling in the tube.
    #[test]
    fn a_part_that_is_not_a_cut_stays_the_rings_sibling() {
        let c = with_solids(json!({
            "by_ring": hole("ring.fore", false),
            "by_plate": hole("plate.aft", false),
            "by_block": hole("block.fore", false),
        }));
        let mut d = Vec::new();
        let t = derive(&c, &mut d);
        assert!(d.is_empty(), "{d:?}");
        for (id, parent) in [
            ("by_ring", "body"),
            ("by_plate", "body"),
            ("by_block", "mount"),
        ] {
            assert_eq!(
                parent_of(&t, id),
                (Some(parent.to_string()), AnchorKind::Inner),
                "{id}"
            );
        }
        assert!(t.children("ring").is_empty());
    }

    /// A cutter of a kind the `inner` rule does not list still cuts the tube.
    #[test]
    fn a_cut_of_a_kind_that_cannot_sit_in_a_tube_resolves_as_before() {
        let c = with_solids(json!({
            "lug": {"type": "launch_lug", "attach": {"to": "plate.fore"}, "cut": true,
                "length": "10 mm", "od": "4 mm"},
        }));
        let mut d = Vec::new();
        let t = derive(&c, &mut d);
        assert!(d.is_empty(), "{d:?}");
        assert_eq!(
            parent_of(&t, "lug"),
            (Some("body".to_string()), AnchorKind::Surface)
        );
        assert!(t.children("plate").is_empty());
    }

    /// Only cuts take a ring cut's parent the new way: a second cut placed
    /// against a ring cut's anchor lands in the ring with it, and a real
    /// part placed there resolves as it did before D10, as the ring's
    /// sibling in the tube, with no diagnostic (an old project stays valid).
    #[test]
    fn a_part_attached_to_a_ring_cut_resolves_as_before() {
        let c = with_solids(json!({
            "vent": hole("ring.fore", true),
            "vent2": hole("vent.fore", true),
            "shelf": {"type": "bulkhead", "attach": {"to": "vent.fore", "at": "aft"}, "length": "3 mm"},
            "pipe": {"type": "inner_tube", "attach": {"to": "vent.aft", "at": "fore"},
                "length": "10 mm", "od": "10 mm"},
            "in_block": hole("block.fore", true),
            "by_block_cut": hole("in_block.fore", false),
        }));
        let mut d = Vec::new();
        let t = derive(&c, &mut d);
        assert!(d.is_empty(), "{d:?}");
        for (id, parent) in [
            ("vent", "ring"),
            ("vent2", "ring"),
            ("shelf", "body"),
            ("pipe", "body"),
            ("in_block", "block"),
            ("by_block_cut", "mount"),
        ] {
            assert_eq!(
                parent_of(&t, id),
                (Some(parent.to_string()), AnchorKind::Inner),
                "{id}"
            );
        }
    }

    /// A real part placed against any cut of a chain that starts at a ring
    /// cut resolves as before D10, however long the chain is.
    #[test]
    fn a_part_attached_further_along_a_cut_chain_resolves_as_before() {
        let c = with_solids(json!({
            "vent": hole("ring.fore", true),
            "vent2": hole("vent.fore", true),
            "vent3": hole("vent2.aft", true),
            "shelf": {"type": "bulkhead", "attach": {"to": "vent2.fore", "at": "aft"}, "length": "3 mm"},
            "pipe": {"type": "inner_tube", "attach": {"to": "vent3.aft", "at": "fore"},
                "length": "10 mm", "od": "10 mm"},
            "in_block": hole("block.fore", true),
            "in_block2": hole("in_block.fore", true),
            "by_block_cut": hole("in_block2.fore", false),
        }));
        let mut d = Vec::new();
        let t = derive(&c, &mut d);
        assert!(d.is_empty(), "{d:?}");
        for (id, parent) in [
            ("vent2", "ring"),
            ("vent3", "ring"),
            ("shelf", "body"),
            ("pipe", "body"),
            ("in_block2", "block"),
            ("by_block_cut", "mount"),
        ] {
            assert_eq!(
                parent_of(&t, id),
                (Some(parent.to_string()), AnchorKind::Inner),
                "{id}"
            );
        }
    }

    /// A ring cut with no `od` takes its parent's bore, and a ring has
    /// none: such a cut resolves as it did before D10, in the tube around
    /// the ring, so an old project stays valid. With an `od` it cuts the
    /// ring.
    #[test]
    fn a_ring_cut_without_od_resolves_as_before() {
        let bare = |to: &str| {
            json!({"type": "bulkhead", "attach": {"to": to, "at": "fore"}, "cut": true,
                "length": "3 mm"})
        };
        let c = with_solids(json!({
            "bare": bare("ring.fore"),
            "bare_block": bare("block.fore"),
            "bare_ring": {"type": "centering_ring", "attach": {"to": "plate.fore", "at": "fore"},
                "cut": true, "length": "3 mm", "id": "4 mm"},
            "sized": hole("ring.aft", true),
            "after_bare": hole("bare.fore", true),
            "bare_after_sized": bare("sized.fore"),
        }));
        let mut d = Vec::new();
        let t = derive(&c, &mut d);
        assert!(d.is_empty(), "{d:?}");
        for (id, parent) in [
            ("bare", "body"),
            ("bare_block", "mount"),
            ("bare_ring", "body"),
            ("sized", "ring"),
            ("after_bare", "body"),
            ("bare_after_sized", "body"),
        ] {
            assert_eq!(
                parent_of(&t, id),
                (Some(parent.to_string()), AnchorKind::Inner),
                "{id}"
            );
        }
    }

    /// A cut in a tube that another cut is placed against is a position
    /// reference, not a solid: both still cut the tube.
    #[test]
    fn a_cut_attached_to_a_tube_cut_still_cuts_the_tube() {
        let c = with_solids(json!({
            "port": hole("body.inner", true),
            "port2": hole("port.aft", true),
        }));
        let mut d = Vec::new();
        let t = derive(&c, &mut d);
        assert!(d.is_empty(), "{d:?}");
        for id in ["port", "port2"] {
            assert_eq!(
                parent_of(&t, id),
                (Some("body".to_string()), AnchorKind::Inner),
                "{id}"
            );
        }
    }
}
