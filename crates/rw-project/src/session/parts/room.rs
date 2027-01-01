//! The room a part has where it sits: the least there is between it and any
//! wall around it, over its whole length.
//!
//! A tube is seldom bare. Couplers and shoulders reach into it, and rings,
//! blocks and other custom parts stand in it, so the bore of the tube alone says
//! too much. Each stretch of a wall is a question of its own about the real
//! solid of the part ([`SolidAsk::BoreFit`]), and whether the part runs into
//! something is what the pair's meeting says, never worked out again here.

use rw_check::{SolidFit, SolidMeeting, SolidMeets, SolidRef};
use rw_geom::ComponentGeometry;
use rw_model::anchors::inner_radius;
use rw_model::{AnchorKind, EvalComponent, EvalShape, EvaluatedModel};
use rw_part::worker::{Bore, NO_ROUND_HOLE, NOT_IN_BORE, SolidAnswer, SolidAsk};

use super::shapes;
use super::solids::{Body, REACH_MM, Table, apply, metres};

/// Stretches and radii nearer than this are the same, in mm.
const SAME_MM: f64 = 1e-6;
/// A part this little beyond a wall touches it, in mm: the limit of the check.
const TOUCH_MM: f64 = 1e-3;

/// What a mount calls the outer wall of a component.
const OUTER: &str = "outer";

type V3 = [f64; 3];

/// A round wall about an axis along the rocket; mm in the rocket's axes.
struct Round {
    from: V3,
    to: V3,
    radius: f64,
}

/// What is left between a part and one wall, and where; mm in the rocket's axes.
struct Room {
    clearance: f64,
    at: V3,
    beyond: [f64; 2],
}

/// What a question about a wall came to.
enum Told {
    /// It is being asked.
    Waits,
    /// There is no such wall where the part is.
    None,
    Room(Room),
    NotChecked(String),
}

/// The tubes `c` is in, the nearest above it first. The tube in front, which a
/// body tube is only fixed to, holds nothing of what is in that one.
pub(super) fn tubes_of<'m>(
    model: &'m EvaluatedModel,
    c: &'m EvalComponent,
) -> Vec<&'m EvalComponent> {
    let mut out = Vec::new();
    let holder =
        |c: &'m EvalComponent| (c.parent.as_deref()).filter(|_| c.containment == AnchorKind::Inner);
    let mut up = holder(c);
    while let Some(t) = up.and_then(|id| model.components.iter().find(|c| c.id == id)) {
        if matches!(
            t.shape,
            EvalShape::BodyTube { .. } | EvalShape::InnerTube { .. } | EvalShape::Coupler { .. }
        ) {
            out.push(t);
        }
        up = holder(t);
    }
    out
}

/// Whether the middle of `a` is in the bore of `tube`: what hangs on a motor tube
/// may be beside it, in the tube around both.
pub(super) fn in_bore(a: &Body<'_>, tube: &EvalComponent, g: &ComponentGeometry) -> bool {
    axis(a, g).is_some_and(|at| off(a, at) <= inner_radius(&tube.shape) * 1000.0)
}

/// Whether somebody put `c` on the outside of the rocket: it, or what it is
/// fixed to, is on the outer side of the airframe. Any other part that is outside
/// its tube has got there by mistake, also one on the outer wall of a tube inside.
fn meant_outside(model: &EvaluatedModel, c: &EvalComponent) -> bool {
    let mut open = vec![c.id.as_str()];
    let mut seen: Vec<&str> = Vec::new();
    while let Some(id) = open.pop() {
        let Some(c) = model.components.iter().find(|c| c.id == id) else {
            continue;
        };
        if seen.contains(&c.id.as_str()) {
            continue;
        }
        seen.push(&c.id);
        if c.containment == AnchorKind::Surface {
            return true;
        }
        if let EvalShape::Part(p) = &c.shape {
            if let Some(m) = &p.mount {
                let on = model.components.iter().find(|c| c.id == m.on);
                let airframe = on.is_some_and(|c| {
                    c.containment == AnchorKind::Axial && !matches!(c.shape, EvalShape::Part(_))
                });
                if airframe && (m.face || m.at == OUTER) {
                    return true;
                }
                open.push(&m.on);
            }
            open.extend(c.parent.as_deref());
        }
    }
    false
}

/// Which ends of a tube have nothing after them. A tube in another one has the
/// room of that one.
fn open_ends(model: &EvaluatedModel, tube: &EvalComponent) -> [bool; 2] {
    if !matches!(tube.shape, EvalShape::BodyTube { .. }) {
        return [false; 2];
    }
    let goes_on = |x: f64, end: fn(&EvalComponent) -> f64| {
        (model.components.iter()).any(|c| {
            c.id != tube.id
                && matches!(
                    c.shape,
                    EvalShape::BodyTube { .. }
                        | EvalShape::NoseCone { .. }
                        | EvalShape::Transition { .. }
                )
                && (end(c) - x).abs() < 1e-6
        })
    };
    [
        !goes_on(tube.x_fore, |c| c.x_aft),
        !goes_on(tube.x_aft, |c| c.x_fore),
    ]
}

/// The middle of a part's box, across the rocket.
fn middle(a: &Body<'_>) -> [f64; 2] {
    [1, 2].map(|k| (a.min[k] + a.max[k]) / 2.0)
}

/// How far the middle of `a` is from the axis through `p`.
fn off(a: &Body<'_>, p: V3) -> f64 {
    let m = middle(a);
    (m[0] - p[1]).hypot(m[1] - p[2])
}

impl Round {
    /// Whether `a` is in it, as far as their boxes tell.
    fn holds(&self, a: &Body<'_>) -> bool {
        let (x0, x1) = (self.from[0], self.to[0]);
        let over = a.max[0].min(x1) - a.min[0].max(x0);
        over > SAME_MM && off(a, self.from) <= self.radius
    }
}

/// Where the axis of the copy of `g` that `a` is nearest to runs, in mm.
fn axis(a: &Body<'_>, g: &ComponentGeometry) -> Option<V3> {
    let all = g.instances.iter().map(|i| i.offset.map(|v| v * 1000.0));
    all.min_by(|p, q| off(a, *p).total_cmp(&off(a, *q)))
}

/// The straight stretches of the bore of a component, each a radius over a
/// length. One that tapers, as inside a nose cone, is no stretch: a cylinder
/// would not say how near the part is.
fn stretches(g: &ComponentGeometry, axis: V3) -> Vec<Round> {
    let mut out: Vec<Round> = Vec::new();
    for w in g.inner.windows(2) {
        let [a, b] = [&w[0], &w[1]];
        let (x0, x1, r) = (a.x * 1000.0, b.x * 1000.0, a.r * 1000.0);
        if r <= SAME_MM || (b.r * 1000.0 - r).abs() > SAME_MM || x1 - x0 <= SAME_MM {
            continue;
        }
        let end = |x: f64| [x + axis[0], axis[1], axis[2]];
        match out.last_mut() {
            Some(l)
                if (l.radius - r).abs() <= SAME_MM && (l.to[0] - end(x0)[0]).abs() <= SAME_MM =>
            {
                l.to = end(x1);
            }
            _ => out.push(Round {
                from: end(x0),
                to: end(x1),
                radius: r,
            }),
        }
    }
    out
}

/// Whether one of two custom parts is fixed to the other. What is between those
/// is their joint and no room.
fn fixed(a: &EvalComponent, b: &EvalComponent) -> bool {
    let on = |c: &EvalComponent, to: &str| {
        let mount = match &c.shape {
            EvalShape::Part(p) => p.mount.as_ref().map(|m| m.on.as_str()),
            _ => None,
        };
        mount == Some(to) || c.parent.as_deref() == Some(to)
    };
    on(a, &b.id) || on(b, &a.id)
}

/// How deep the boxes of two solids that share space are in one another.
fn sunk(a: &Body<'_>, b: &Body<'_>) -> f64 {
    let deep = |k: usize| a.max[k].min(b.max[k]) - a.min[k].max(b.min[k]);
    deep(0).min(deep(1)).min(deep(2)).max(TOUCH_MM)
}

impl Table<'_> {
    /// The room `a` has in `wall`.
    fn room(&mut self, a: &Body<'_>, wall: &Round) -> Told {
        let Some((at, _)) = a.part else {
            return Told::None;
        };
        let home = shapes::back(&at);
        let clean = |p: V3| p.map(|v| (v * 1e9).round() / 1e9 + 0.0);
        let bore = Bore {
            from: clean(apply(&home, wall.from)),
            to: clean(apply(&home, wall.to)),
            radius: (wall.radius * 1e9).round() / 1e9,
        };
        let scene = self.scene(a, &[]);
        let ask = SolidAsk::BoreFit {
            solid: a.id(),
            bore,
        };
        match self.ask(scene, ask) {
            None => Told::Waits,
            Some(SolidAnswer::Fit(f)) => Told::Room(Room {
                clearance: f.clearance,
                at: apply(&at, f.at),
                beyond: f.beyond,
            }),
            Some(SolidAnswer::NotChecked(why)) if why.ends_with(NOT_IN_BORE) => Told::None,
            Some(SolidAnswer::NotChecked(why)) => Told::NotChecked(why),
            Some(_) => Told::NotChecked("the CAD worker answered something else".to_owned()),
        }
    }

    /// The round holes of the custom part `b` that run along the rocket, if `a`
    /// can be in one of them. `None` while they are asked for.
    fn holes(&mut self, a: &Body<'_>, b: &Body<'_>) -> Option<Result<Vec<Round>, String>> {
        let (at, of) = b.part?;
        let m = middle(a);
        let around = (0..2).all(|k| b.min[k + 1] <= m[k] && m[k] <= b.max[k + 1]);
        let over = a.max[0].min(b.max[0]) - a.min[0].max(b.min[0]);
        if !around || over <= SAME_MM {
            return Some(Ok(Vec::new()));
        }
        let faces = match self.faces(of)? {
            Ok(faces) => faces,
            Err(why) => return Some(Err(why)),
        };
        let mut told: Vec<String> = Vec::new();
        let mut out = Vec::new();
        let mut waits = false;
        for f in faces {
            if f.shape.as_deref() != Some("cylinder") || told.contains(&f.name) {
                continue;
            }
            let scene = self.scene(b, &[]);
            let ask = SolidAsk::Openings {
                solid: b.id(),
                face: Some(f.name.clone()),
                reach: REACH_MM,
            };
            match self.ask(scene, ask) {
                None => waits = true,
                Some(SolidAnswer::Openings(holes)) => {
                    for h in holes {
                        told.extend(h.faces);
                        let [from, to] = [0, 1].map(|i| apply(&at, h.ends[i].at));
                        // One across the rocket is not around what lies along it.
                        let aside = (to[1] - from[1]).hypot(to[2] - from[2]);
                        if aside > SAME_MM * (to[0] - from[0]).abs() {
                            continue;
                        }
                        let (from, to) = match from[0] <= to[0] {
                            true => (from, to),
                            false => (to, from),
                        };
                        out.push(Round {
                            from,
                            to,
                            radius: h.diameter / 2.0,
                        });
                    }
                }
                Some(SolidAnswer::NotChecked(why)) if why.ends_with(NO_ROUND_HOLE) => {}
                Some(SolidAnswer::NotChecked(why)) => return Some(Err(why)),
                Some(_) => {}
            }
        }
        (!waits).then_some(Ok(out))
    }

    /// How deep two custom parts that share space are in one another, and where
    /// if that is known: by how much one is too wide for the hole of the other it
    /// is in, or else as far as their boxes are. `None` while it is asked for.
    fn depth(&mut self, a: &Body<'_>, b: &Body<'_>) -> Option<(f64, Option<V3>)> {
        let mut least = (sunk(a, b), None);
        let mut waits = false;
        for (rod, block) in [(a, b), (b, a)] {
            let holes = match self.holes(rod, block) {
                None => {
                    waits = true;
                    continue;
                }
                // That they overlap is known without it.
                Some(holes) => holes.unwrap_or_default(),
            };
            for w in holes.iter().filter(|w| w.holds(rod)) {
                match self.room(rod, w) {
                    Told::Waits => waits = true,
                    Told::Room(r) if r.clearance < 0.0 && -r.clearance < least.0 => {
                        least = (-r.clearance, Some(r.at));
                    }
                    _ => {}
                }
            }
        }
        (!waits).then_some(least)
    }

    /// How `a` fits where it is: in the bore of `tube`, and past everything else
    /// that is around it or in its way there. `met` has the meetings of `a`.
    pub(super) fn fit<'g>(
        &mut self,
        a: &Body<'_>,
        (tube, g): (&EvalComponent, &ComponentGeometry),
        parts: &[Body<'_>],
        others: &[Body<'_>],
        of: impl Fn(&str) -> Option<&'g ComponentGeometry>,
        met: &[SolidMeeting],
    ) -> Option<SolidFit> {
        // Of several tubes, the one it is in.
        let at = axis(a, g)?;
        let end = |x: f64| [x * 1000.0 + at[0], at[1], at[2]];
        let own = Round {
            from: end(tube.x_fore),
            to: end(tube.x_aft),
            radius: inner_radius(&tube.shape) * 1000.0,
        };
        let outside = !in_bore(a, tube, g);
        if own.radius <= 0.0 || (outside && meant_outside(self.model, a.c)) {
            return None;
        }
        let mut out = SolidFit {
            a: a.is(),
            tube: tube.id.clone(),
            clearance: None,
            wall: None,
            tube_clearance: None,
            beyond: [0.0; 2],
            open: open_ends(self.model, tube),
            at: None,
            why: None,
        };
        // The least so far, in mm, and what it is to.
        let mut least: Option<(f64, V3, SolidRef)> = None;
        let mut nearer = |clearance: f64, at: V3, wall: SolidRef| {
            if (least.as_ref()).is_none_or(|(c, ..)| clearance < *c - SAME_MM) {
                least = Some((clearance, at, wall));
            }
        };
        let mut waits = false;
        let mut why: Option<String> = None;
        match self.room(a, &own) {
            Told::Waits => waits = true,
            Told::Room(r) => {
                out.tube_clearance = Some(metres(r.clearance));
                out.beyond = r.beyond.map(metres);
                let wall = SolidRef {
                    component: tube.id.clone(),
                    copy: None,
                };
                nearer(r.clearance, r.at, wall);
            }
            // The other walls would say no more of a part that cannot be read.
            Told::NotChecked(w) => {
                out.why = Some(w);
                return Some(out);
            }
            Told::None => {
                out.why = Some(format!("nothing of `{}`{NOT_IN_BORE}", a.id()));
                return Some(out);
            }
        }

        let me = a.is();
        for b in parts.iter().chain(others) {
            let is = b.is();
            if is == me || b.c.id == tube.id || (b.part.is_some() && fixed(a.c, b.c)) {
                continue;
            }
            let found = (met.iter())
                .find(|m| (m.a == me && m.b == is) || (m.a == is && m.b == me))
                .map(|m| (m.how, m.volume, m.at));
            let how = found.map(|(how, ..)| how);
            let walls = match b.part {
                Some(_) if how == Some(SolidMeets::Overlap) => {
                    match self.depth(a, b) {
                        None => waits = true,
                        Some((deep, at)) => {
                            let met = found.and_then(|(.., at)| at).unwrap_or_default();
                            nearer(-deep, at.unwrap_or(met.map(|v| v * 1000.0)), is);
                        }
                    }
                    continue;
                }
                Some(_) => match self.holes(a, b) {
                    None => {
                        waits = true;
                        continue;
                    }
                    Some(Ok(walls)) => walls,
                    Some(Err(w)) => {
                        why.get_or_insert(format!("the room to `{}`: {w}", b.id()));
                        continue;
                    }
                },
                None => of(&b.c.id)
                    .and_then(|g| Some(stretches(g, axis(a, g)?)))
                    .unwrap_or_default(),
            };
            let mut runs_in = how == Some(SolidMeets::Overlap);
            for w in walls.iter().filter(|w| w.holds(a)) {
                // One that is outside the tube is behind its wall.
                let inside = w.from[0].max(a.min[0]) >= own.from[0] - SAME_MM
                    && w.to[0].min(a.max[0]) <= own.to[0] + SAME_MM;
                if inside && w.radius >= own.radius - SAME_MM {
                    continue;
                }
                let r = match self.room(a, w) {
                    Told::Waits => {
                        waits = true;
                        continue;
                    }
                    Told::None => continue,
                    Told::NotChecked(w) => {
                        why.get_or_insert(format!("the room to `{}`: {w}", b.id()));
                        continue;
                    }
                    Told::Room(r) => r,
                };
                if r.clearance >= -TOUCH_MM {
                    nearer(r.clearance.max(0.0), r.at, is.clone());
                    continue;
                }
                match found {
                    Some((SolidMeets::Overlap, ..)) => {
                        runs_in = false;
                        nearer(r.clearance, r.at, is.clone());
                    }
                    // What they share is nothing by the project's own measure.
                    Some((SolidMeets::Contact, Some(_), _)) => nearer(0.0, r.at, is.clone()),
                    Some((SolidMeets::NotChecked, ..)) => {
                        why.get_or_insert(format!(
                            "whether it runs into `{}` could not be told",
                            b.id()
                        ));
                    }
                    // The part is around it, or passes through a slot of it.
                    Some(_) => {}
                    None => waits = true,
                }
            }
            if runs_in {
                let at = found.and_then(|(.., at)| at).unwrap_or_default();
                nearer(-sunk(a, b), at.map(|v| v * 1000.0), is);
            }
        }
        if waits {
            return None;
        }
        match (why, least) {
            (Some(w), _) => out.why = Some(w),
            (None, Some((clearance, at, wall))) => {
                out.clearance = Some(metres(clearance));
                out.at = Some(at.map(metres));
                out.wall = Some(wall);
            }
            (None, None) => {}
        }
        Some(out)
    }
}
