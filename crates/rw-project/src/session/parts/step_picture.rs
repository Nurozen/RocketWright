//! The small picture an edit answers with: the part after the step, cut open
//! where the step changed it, so that the reply shows what it did and nobody
//! has to ask for a picture to see it.
//!
//! The plane goes through one of the faces the step made or changed. Which way
//! it runs follows from that face: along the axis of a hole, across a rounded
//! edge or a strip, square to a flat face, and of the planes left the one that
//! shows the most of the part. The picture looks straight at it, as a drawing does.

use std::collections::BTreeSet;

use rw_api::{
    PartEditOut, PartFeatureChangeKind as Kind, PartView, PictureFrom, ScenePaper, ScenePose,
    SceneStyle, SectionCut,
};
use rw_model::components::appearance::{self, Pbr};
use rw_model::parts::PartUse;
use rw_part::document::{Feature, FieldValue, PartDoc, RefKind};
use rw_part::looks::land;
use rw_part::mesh::MeshFile;
use rw_part::worker::PartBuilt;

use super::Session;
use super::picture::{PartPicture, Stage, cross, dot};

/// Twice what a card in a chat has room for. The picture is as low as the part
/// lets it be, down to `LOW`.
const WIDE: f64 = 640.0;
const HIGH: f64 = 224.0;
const LOW: f64 = 112.0;
/// What a step changed: the app's accent, as its page shows what a feature
/// made, and lighter, for lines a few pixels wide.
const CHANGED: [u8; 3] = [0x4f, 0xd8, 0xcc];
/// Of the part's surface: with more of it changed, the colour tells nothing.
const MOST: f64 = 0.5;
/// What changed is at least this part of the picture's width.
const LEAST: f64 = 1.0 / 40.0;
/// A part is laid down when that makes it so many times as large.
const TURNED: f64 = 1.5;
/// How many times as long as it is wide a face is that counts as a strip.
const STRIP: f64 = 5.0;
/// The part is at least this part of the picture's width across its short side.
/// A strip of lights is no more than a hair when all of it is shown.
const THIN: f64 = 1.0 / 32.0;
/// Room round the part, and the least of it that is shown.
const ROOM: f64 = 1.08;

/// Some of a part's surface.
#[derive(Debug, Clone, Copy)]
struct Patch {
    area: f64,
    min: [f64; 3],
    max: [f64; 3],
    /// Sum of the normals, and of their squares, by area.
    normal: [f64; 3],
    square: [f64; 3],
}

impl Patch {
    fn middle(&self) -> [f64; 3] {
        [0, 1, 2].map(|k| 0.5 * (self.min[k] + self.max[k]))
    }
}

impl Session {
    /// What to draw of the part `out` is about. `None` when the edit left
    /// nothing to draw, when the part was changed again since, and when its
    /// meshes are not at hand: nothing is built for this.
    pub fn step_picture(&mut self, out: &PartEditOut) -> Option<PartPicture> {
        let id = out.part.as_str();
        if !out.applied || self.part_revision(id) != out.revision {
            return None;
        }
        let (built, files) = self.shape(&PartUse::plain(id)).ok()??;
        let doc = self.document(id).ok()?;
        let looks = land(doc, &built.bodies, &built.named).looks;
        let changed = changed_faces(out, doc, &built);
        let (mut all, mut some) = (Vec::new(), Vec::new());
        for f in &files {
            for face in &f.faces {
                let range = face.triangles.start as usize..face.triangles.end as usize;
                let Some(p) = patch(f, &f.triangles[range]) else {
                    continue;
                };
                all.push(p);
                if changed.contains(face.name.as_str()) {
                    some.push(p);
                }
            }
        }
        let area = |of: &[Patch]| of.iter().map(|p| p.area).sum::<f64>();
        let whole = hull(&all)?;
        let marked = !some.is_empty() && area(&some) < MOST * area(&all);
        // A picture square to the way the part grew would not show it.
        let grew = [0, 1, 2].map(|k| {
            (out.bodies.iter()).any(|b| match (&b.before, &b.after) {
                (Some(a), Some(b)) => {
                    let moved = |a: [f64; 3], b: [f64; 3]| (a[k] - b[k]).abs() > 1e-3;
                    moved(a.min_mm, b.min_mm) || moved(a.max_mm, b.max_mm)
                }
                _ => false,
            })
        });
        // When most of the part is new, no one face is what the step did.
        let most = match marked || some.is_empty() {
            true => None,
            false => across(&all, whole, grew),
        };
        let (axis, at) = most.or_else(|| plane(&some, whole, grew)).or_else(|| {
            // Something went and left no face of its own.
            let body = out.bodies.iter().rev().find_map(|b| b.after.as_ref())?;
            Some((shortest(whole, [true; 3]), body.center_mm))
        })?;

        let mut stage = Stage::default();
        for (b, file) in built.bodies.iter().zip(&files) {
            let here = appearance::face(None, &looks, &b.name, "");
            let item = stage.put(&b.name, file, ScenePose::HERE, here, SceneStyle::Solid);
            for f in &file.faces {
                let look = match marked && changed.contains(f.name.as_str()) {
                    true => Pbr {
                        color: CHANGED,
                        ..appearance::resolve(None)
                    },
                    false => appearance::face(None, &looks, &b.name, &f.name),
                };
                if marked && changed.contains(f.name.as_str()) {
                    item.marked.insert(f.name.clone());
                }
                if look != here {
                    item.faces.insert(f.name.clone(), look);
                }
            }
        }
        let view = [PartView::Front, PartView::Side, PartView::Top][axis];
        // `Front` looks from -x and `Side` from -y; `Top` from +z.
        let mut normal = [0.0; 3];
        normal[axis] = if axis == 2 { 1.0 } else { -1.0 };
        // What one look is for: the largest of what changed, and not all of it,
        // which may be spread over the part.
        let spot = (some.iter().filter(|_| marked))
            .max_by(|a, b| a.area.total_cmp(&b.area))
            .map(|p| (p.min, p.max));
        let shot = frame(axis, whole, spot, at);
        let camera = PictureFrom {
            up: Some(shot.up),
            center_mm: Some(shot.center),
            height_mm: Some(shot.tall),
            ..PictureFrom::default()
        };
        let section = SectionCut {
            normal,
            through_mm: Some(at),
        };
        let mut scene =
            (stage.taken(view, Some(&camera), Some(&section), shot.size, false)).ok()?;
        scene.request.paper = ScenePaper::Dark;
        Some(PartPicture {
            scene,
            part: id.to_owned(),
            revision: out.revision.clone().unwrap_or_default(),
            bodies: Vec::new(),
        })
    }
}

/// Where the picture is taken from, and its size.
#[derive(Debug)]
struct Shot {
    up: [f64; 3],
    center: [f64; 3],
    /// From the lower to the upper edge, mm.
    tall: f64,
    size: (u32, u32),
}

/// All of the part that is `whole`, seen along `axis`, as large as the picture
/// can have it: lying, when it would stand in a narrow column. Nearer by, round
/// `at`, when what changed (`spot`) or the part itself would be too small to see.
fn frame(
    axis: usize,
    whole: ([f64; 3], [f64; 3]),
    spot: Option<([f64; 3], [f64; 3])>,
    at: [f64; 3],
) -> Shot {
    let long = |of: ([f64; 3], [f64; 3]), k: usize| of.1[k] - of.0[k];
    let (mut right, mut up) = [(1, 2), (0, 2), (0, 1)][axis];
    // How wide a picture is that holds so much.
    let holds = |r: f64, u: f64| ROOM * r.max(u * WIDE / HIGH);
    if holds(long(whole, right), long(whole, up))
        > TURNED * holds(long(whole, up), long(whole, right))
    {
        (right, up) = (up, right);
    }
    let (r, u) = (long(whole, right), long(whole, up));
    let fits = holds(r, u).max(0.1);
    // The short side is shown whole as long as that leaves something to see.
    let near = spot.map_or(fits, |s| {
        let close = long(s, right).max(long(s, up)) / LEAST;
        close.max(holds(0.0, r.min(u)))
    });
    let wide = fits.min(near).min(r.min(u).max(0.05) / THIN).max(0.1);
    let high = (u * ROOM * WIDE / wide).clamp(LOW, HIGH).round();
    let tall = wide * high / WIDE;
    let mut center = [0, 1, 2].map(|k| 0.5 * (whole.0[k] + whole.1[k]));
    for (k, half) in [(right, 0.5 * wide), (up, 0.5 * tall)] {
        // No further out than the part goes, where it is larger.
        let (lo, hi) = (whole.0[k] + half / ROOM, whole.1[k] - half / ROOM);
        if lo < hi {
            center[k] = at[k].clamp(lo, hi);
        }
    }
    let mut way = [0.0; 3];
    way[up] = 1.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Shot {
        up: way,
        center,
        tall,
        size: (WIDE as u32, high as u32),
    }
}

/// The names of the faces the edit made or changed. A sketch has none: those of
/// what is made from it stand for it.
fn changed_faces<'b>(out: &PartEditOut, doc: &PartDoc, built: &'b PartBuilt) -> BTreeSet<&'b str> {
    let of = |ids: &BTreeSet<&str>| -> BTreeSet<&'b str> {
        (built.named.iter())
            .filter(|n| n.kind == RefKind::Face)
            .filter(|n| n.feature.as_deref().is_some_and(|f| ids.contains(f)))
            .map(|n| n.name.as_str())
            .collect()
    };
    let named = |kinds: &[Kind]| -> BTreeSet<&str> {
        let mut ids: BTreeSet<&str> = (out.features.iter())
            .filter(|f| kinds.contains(&f.change))
            .map(|f| f.id.as_str())
            .collect();
        // In the order of the list, so that a plane, the sketch on it and what
        // is made of that all follow.
        for f in &doc.features {
            let flat = |id: &str| of(&BTreeSet::from([id])).is_empty();
            if uses(f).any(|id| ids.contains(id) && flat(id)) {
                ids.insert(&f.id);
            }
        }
        ids
    };
    let done = of(&named(&[Kind::Added, Kind::Changed]));
    match done.is_empty() {
        false => done,
        true => of(&named(&[
            Kind::Added,
            Kind::Changed,
            Kind::Moved,
            Kind::Rebuilt,
        ])),
    }
}

/// The features `f` is made from.
fn uses(f: &Feature) -> impl Iterator<Item = &str> {
    f.fields.values().flat_map(|v| -> Vec<&str> {
        match v {
            FieldValue::Profiles(p) => vec![&p.sketch],
            FieldValue::References(r) => r.iter().filter_map(|r| r.feature_id()).collect(),
            _ => Vec::new(),
        }
    })
}

fn patch(mesh: &MeshFile, triangles: &[[u32; 3]]) -> Option<Patch> {
    let mut out = Patch {
        area: 0.0,
        min: [f64::INFINITY; 3],
        max: [f64::NEG_INFINITY; 3],
        normal: [0.0; 3],
        square: [0.0; 3],
    };
    for t in triangles {
        let [p, q, r] = t.map(|i| mesh.positions[i as usize].map(f64::from));
        let side = |a: [f64; 3]| [0, 1, 2].map(|k| a[k] - p[k]);
        let n = cross(side(q), side(r));
        let twice = dot(n, n).sqrt();
        if twice <= 0.0 {
            continue;
        }
        out.area += 0.5 * twice;
        for k in 0..3 {
            out.min[k] = out.min[k].min(p[k]).min(q[k]).min(r[k]);
            out.max[k] = out.max[k].max(p[k]).max(q[k]).max(r[k]);
            out.normal[k] += 0.5 * n[k];
            out.square[k] += 0.5 * n[k] * n[k] / twice;
        }
    }
    (out.area > 0.0).then_some(out)
}

fn hull(of: &[Patch]) -> Option<([f64; 3], [f64; 3])> {
    (of.iter().map(|p| (p.min, p.max))).reduce(|(lo, hi), (a, b)| {
        (
            [0, 1, 2].map(|k| lo[k].min(a[k])),
            [0, 1, 2].map(|k| hi[k].max(b[k])),
        )
    })
}

/// The axis along which the part is shortest, of those that may be: the plane
/// square to it shows the most of the part.
fn shortest(whole: ([f64; 3], [f64; 3]), may: [bool; 3]) -> usize {
    // y first, then z: a part lies along x more often than not.
    ([1, 2, 0].into_iter())
        .filter(|k| may[*k])
        .min_by(|a, b| {
            let long = |k: usize| whole.1[k] - whole.0[k];
            long(*a).total_cmp(&long(*b))
        })
        .unwrap_or(1)
}

/// The plane through the middle of the part that shows the most of it, where it
/// meets the part there.
fn across(
    all: &[Patch],
    whole: ([f64; 3], [f64; 3]),
    grew: [bool; 3],
) -> Option<(usize, [f64; 3])> {
    let may = match grew.contains(&false) {
        true => grew.map(|g| !g),
        false => [true; 3],
    };
    let k = shortest(whole, may);
    let at = [0, 1, 2].map(|k| 0.5 * (whole.0[k] + whole.1[k]));
    let met = all.iter().any(|p| p.min[k] < at[k] && at[k] < p.max[k]);
    met.then_some((k, at))
}

/// The plane for what changed: the axis it is square to and a point on it.
/// The part is to be seen along `grew`.
fn plane(
    changed: &[Patch],
    whole: ([f64; 3], [f64; 3]),
    grew: [bool; 3],
) -> Option<(usize, [f64; 3])> {
    let largest = changed.iter().map(|p| p.area).fold(0.0, f64::max);
    let of = |p: &Patch| {
        let share = p.square.map(|s| s / p.area);
        let least = share.into_iter().fold(f64::INFINITY, f64::min);
        let lies = share.map(|s| s < least + 0.1);
        let net = dot(p.normal, p.normal).sqrt() / p.area;
        // Closed round, as a hole or a peg: its normals cancel, and the plane
        // holds the axis they are all square to.
        let may = match net < 0.3 && lies.contains(&false) {
            true => lies.map(|l| !l),
            false => lies,
        };
        let both = [0, 1, 2].map(|k| may[k] && !grew[k]);
        let may = match both.contains(&true) {
            true => both,
            false => may,
        };
        // A strip is seen in its profile and not from end to end.
        let long = [0, 1, 2].map(|k| p.max[k] - p.min[k]);
        let strip =
            (0..3).find(|k| may[*k] && (0..3).all(|o| o == *k || long[*k] > STRIP * long[o]));
        (strip.unwrap_or_else(|| shortest(whole, may)), p.middle())
    };
    let through = |(k, at): (usize, [f64; 3])| {
        let hit = |p: &&Patch| p.min[k] <= at[k] && at[k] <= p.max[k];
        changed.iter().filter(hit).count()
    };
    // Of equals, the plane that meets the most of what changed, and then the
    // first.
    let mut best: Option<(usize, (usize, [f64; 3]))> = None;
    for p in changed.iter().filter(|p| p.area > 0.9 * largest) {
        let cut = of(p);
        let n = through(cut);
        if best.is_none_or(|b| n > b.0) {
            best = Some((n, cut));
        }
    }
    best.map(|b| b.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHOLE: ([f64; 3], [f64; 3]) = ([0.0, -30.0, 0.0], [150.0, 30.0, 40.0]);

    fn of(area: f64, min: [f64; 3], max: [f64; 3], normal: [f64; 3], square: [f64; 3]) -> Patch {
        Patch {
            area,
            min,
            max,
            normal: normal.map(|n| n * area),
            square: square.map(|n| n * area),
        }
    }

    #[test]
    fn a_hole_is_cut_along_its_axis() {
        let hole = |x: f64, y: f64| {
            let (lo, hi) = ([x - 1.0, y - 1.0, 0.0], [x + 1.0, y + 1.0, 8.0]);
            of(50.0, lo, hi, [0.0; 3], [0.5, 0.5, 0.0])
        };
        let still = [false; 3];
        // The long way of the part, through the row that has two of them.
        let holes = [hole(20.0, 9.0), hole(20.0, -9.0), hole(80.0, -9.0)];
        let cut = plane(&holes, WHOLE, still);
        assert_eq!(cut, Some((1, [20.0, -9.0, 4.0])));
        // Across, when the part grew sideways.
        assert_eq!(plane(&holes, WHOLE, [false, true, false]).unwrap().0, 0);
        assert_eq!(plane(&[], WHOLE, still), None);
    }

    #[test]
    fn what_is_mostly_new_is_cut_through_its_middle() {
        let still = [false; 3];
        let side = |x: f64| {
            of(
                2400.0,
                [x, -30.0, 0.0],
                [x, 30.0, 40.0],
                [1.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
            )
        };
        let ends = [side(0.0), side(150.0)];
        assert_eq!(across(&ends, WHOLE, still), Some((2, [75.0, 0.0, 20.0])));
        assert_eq!(across(&ends, WHOLE, [true, false, true]).unwrap().0, 1);
        // Two lids, and nothing between them.
        let lid = |z: f64| {
            of(
                9000.0,
                [0.0, -30.0, z],
                [150.0, 30.0, z],
                [0.0, 0.0, 1.0],
                [0.0, 0.0, 1.0],
            )
        };
        assert_eq!(across(&[lid(0.0), lid(40.0)], WHOLE, still), None);
    }

    /// The width of the picture in mm.
    fn shown(s: &Shot) -> f64 {
        s.tall * f64::from(s.size.0) / f64::from(s.size.1)
    }

    #[test]
    fn the_part_fills_its_picture() {
        let box_of = |x: f64, y: f64, z: f64| ([0.0; 3], [x, y, z]);
        let at = [10.0, 0.5, 0.5];
        // A ring is as high as a picture may be.
        let ring = frame(0, box_of(280.0, 38.0, 38.0), None, at);
        assert_eq!(ring.size, (640, 224));
        assert!((ring.tall - 38.0 * ROOM).abs() < 1e-9, "{ring:?}");
        // A tube from end to end has a low picture.
        let long = frame(1, box_of(280.0, 38.0, 38.0), None, at);
        assert_eq!(long.size, (640, 112));
        assert!((shown(&long) - 280.0 * ROOM).abs() < 1e-9, "{long:?}");
        // One that stands lies down.
        let stands = frame(1, box_of(38.0, 38.0, 280.0), None, at);
        assert_eq!((stands.up, stands.size), ([1.0, 0.0, 0.0], long.size));
        assert!((stands.tall - long.tall).abs() < 1e-9);
        let plate = frame(2, box_of(60.0, 40.0, 3.0), None, at);
        assert_eq!(plate.up, [0.0, 1.0, 0.0]);
    }

    #[test]
    fn a_picture_goes_near_to_what_is_small() {
        let tube = ([0.0; 3], [280.0, 38.0, 38.0]);
        let hole = ([20.0, 17.0, 36.0], [23.0, 20.0, 38.0]);
        let s = frame(1, tube, Some(hole), [21.5, 19.0, 37.0]);
        assert!(shown(&s) < 125.0 && s.tall > 38.0, "{s:?}");
        // The end of the tube is in it, and no more of what is beyond.
        let edge = s.center[0] - 0.5 * shown(&s);
        assert!(edge < 0.0 && edge > -0.05 * shown(&s), "{edge}");
        // Of a strip of lights, as many as can be told apart.
        let strip = ([0.0; 3], [265.0, 10.0, 1.9]);
        let s = frame(1, strip, None, [100.0, 5.0, 1.0]);
        assert!((shown(&s) - 1.9 * 32.0).abs() < 1e-9, "{s:?}");
        assert!((s.center[0] - 100.0).abs() < 1e-9);
        // A sheet of no thickness has a picture all the same.
        let none = frame(1, ([0.0; 3], [265.0, 10.0, 0.0]), None, [0.0; 3]);
        assert!(none.tall > 0.0 && none.size == (640, 112));
    }

    #[test]
    fn a_rounded_edge_is_cut_across_and_a_flat_face_square_to_it() {
        let still = [false; 3];
        let edge = of(
            300.0,
            [0.0, 28.0, 38.0],
            [150.0, 30.0, 40.0],
            [0.0, 0.64, 0.64],
            [0.0, 0.5, 0.5],
        );
        assert_eq!(plane(&[edge], WHOLE, still).unwrap().0, 0);
        let (lo, hi) = ([40.0, -10.0, 40.0], [60.0, 10.0, 40.0]);
        let top = of(400.0, lo, hi, [0.0, 0.0, 1.0], [0.0, 0.0, 1.0]);
        assert_eq!(plane(&[top], WHOLE, still), Some((1, [50.0, 0.0, 40.0])));
        // One that runs along the part has a profile to show.
        let (lo, hi) = ([0.0, -10.0, 40.0], [150.0, 10.0, 40.0]);
        let strip = of(3000.0, lo, hi, [0.0, 0.0, 1.0], [0.0, 0.0, 1.0]);
        assert_eq!(plane(&[strip], WHOLE, still).unwrap().0, 0);
    }
}
