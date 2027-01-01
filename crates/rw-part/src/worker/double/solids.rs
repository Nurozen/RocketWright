//! Placed solids without a kernel: each is the box round its bodies.

use std::collections::BTreeMap;

use super::super::{
    BodyReport, Bore, BoreFit, CadError, CadErrorCode, CheckSolids, Cover, ExportSolids,
    FeatureStatus, Meeting, Meets, Motion, NOT_IN_BORE, Opening, OpeningEnd, PlacedSolid,
    SolidAnswer, SolidAsk, SolidScene, SolidSource, SolidsChecked, SolidsExported, ThinWall,
};
use super::{no_such, shape, whole};

/// The least and the most of it along each axis.
type Box3 = ([f64; 3], [f64; 3]);

const NOWHERE: Box3 = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);

/// A placed solid as the stand-in has it: a box, or why there is none.
struct Placed<'a> {
    id: &'a str,
    pose: &'a Motion,
    /// Its box in its own axes.
    own: Result<Box3, String>,
}

impl Placed<'_> {
    fn put(&self, p: [f64; 3]) -> [f64; 3] {
        self.pose
            .map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3])
    }

    /// The box round it where it sits.
    fn placed(&self) -> Result<Box3, String> {
        let (min, max) = self.own.clone()?;
        let corners = (0..8usize).map(|bits| {
            self.put([0, 1, 2].map(|i| if bits >> i & 1 == 1 { max[i] } else { min[i] }))
        });
        Ok(corners.fold(NOWHERE, |(a, b), p| {
            (
                [0, 1, 2].map(|i| a[i].min(p[i])),
                [0, 1, 2].map(|i| b[i].max(p[i])),
            )
        }))
    }
}

/// What two boxes share: the least and the most of it, along each axis.
fn shared(a: Box3, b: Box3) -> Box3 {
    let low = [0, 1, 2].map(|i| a.0[i].max(b.0[i]));
    (low, [0, 1, 2].map(|i| a.1[i].min(b.1[i])))
}

fn meets(a: &Placed<'_>, b: &Placed<'_>) -> Meets {
    let (a, b) = match (a.placed(), b.placed()) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(why), _) | (_, Err(why)) => return Meets::NotChecked { why },
    };
    let (low, high) = shared(a, b);
    let sides = [0, 1, 2].map(|i| high[i] - low[i]);
    match sides.iter().copied().fold(f64::INFINITY, f64::min) {
        least if least < -1e-9 => Meets::Apart,
        least if least < 1e-9 => Meets::Contact,
        _ => Meets::Overlap {
            volume: sides.iter().product(),
            at: [0, 1, 2].map(|i| (low[i] + high[i]) / 2.0),
        },
    }
}

fn bad(what: String) -> CadError {
    CadError::new(CadErrorCode::BadRequest, what)
}

/// The bodies of a source in its own axes, and what is wrong with it.
fn bodies(
    scene: &SolidScene,
    of: &SolidSource,
) -> Result<(Vec<BodyReport>, Option<String>), CadError> {
    match of {
        SolidSource::Part { part, body } => {
            let part = (scene.parts.get(*part as usize))
                .ok_or_else(|| bad(format!("part {part} was not sent")))?;
            let built = whole(part);
            let wanted = |b: &BodyReport| body.as_ref().is_none_or(|n| *n == b.name);
            let bodies: Vec<BodyReport> = built.bodies.into_iter().filter(wanted).collect();
            if let (true, Some(body)) = (bodies.is_empty(), body) {
                return Err(no_such(body));
            }
            let mut failed = built.features.iter();
            let failed = failed.find(|f| f.status == FeatureStatus::Failed);
            let id = &part.part.id;
            Ok((
                bodies,
                failed.map(|f| format!("feature `{}` of `{id}` does not build", f.id)),
            ))
        }
        SolidSource::Shape { shape: i } => {
            let sent = (scene.shapes.get(*i as usize))
                .ok_or_else(|| bad(format!("shape {i} was not sent")))?;
            Ok((shape(sent).bodies, None))
        }
    }
}

fn boxed(s: &PlacedSolid, own: Result<Box3, String>) -> Placed<'_> {
    Placed {
        id: &s.id,
        pose: &s.pose,
        own,
    }
}

/// The solids of a scene as one file: a line for each body, with its name and
/// its box where it sits.
///
/// # Errors
/// When one is not there, does not build, or has the name of another.
pub fn export_solids(request: &ExportSolids) -> Result<(SolidsExported, Vec<u8>), CadError> {
    let mut all: Vec<BodyReport> = Vec::new();
    for s in &request.scene.solids {
        let (own, failed) = bodies(&request.scene, &s.of)?;
        if let Some(why) = failed {
            return Err(bad(why));
        }
        for (i, mut b) in own.into_iter().enumerate() {
            let one = boxed(s, Ok((b.min, b.max)));
            (b.min, b.max) = one.placed().map_err(bad)?;
            b.center = one.put(b.center);
            b.name = match i {
                0 => s.id.clone(),
                n => format!("{}.{}", s.id, n + 1),
            };
            b.label.clone_from(&b.name);
            if all.iter().any(|o| o.name == b.name) {
                return Err(bad(format!("two solids are called `{}`", b.name)));
            }
            all.push(b);
        }
    }
    if all.is_empty() {
        return Err(bad("there is no solid to write".to_owned()));
    }
    let lines: Vec<String> = (all.iter().enumerate())
        .map(|(i, b)| {
            format!(
                "#{}=STAND_IN('{}',{:?},{:?});\n",
                i + 1,
                b.name,
                b.min,
                b.max
            )
        })
        .collect();
    let text = format!(
        "ISO-10303-21;\nHEADER;\nFILE_NAME('{}','',(''),(''),'','','');\nENDSEC;\nDATA;\n{}ENDSEC;\nEND-ISO-10303-21;\n",
        request.product,
        lines.concat()
    );
    let said = SolidsExported {
        bytes: text.len() as u64,
        faces_by_surface: BTreeMap::from([("plane".to_owned(), 6 * all.len() as u32)]),
        bodies: all,
    };
    Ok((said, text.into_bytes()))
}

/// Checks the solids of a scene as if each were the box round its bodies. A
/// part with a feature that fails is not checked. Each has one hole of 4 mm in
/// the middle of it, up along its own z, and its thinnest wall is as thick as
/// its box is thin.
///
/// # Errors
/// When something asked about is not in the scene.
pub fn check(request: &CheckSolids) -> Result<SolidsChecked, CadError> {
    let scene = &request.scene;
    let mut all: Vec<Placed<'_>> = Vec::new();
    for s in &scene.solids {
        if all.iter().any(|p| p.id == s.id) {
            return Err(bad(format!("two solids are called `{}`", s.id)));
        }
        let (bodies, failed) = bodies(scene, &s.of)?;
        let around = bodies.iter().fold(NOWHERE, |(a, b), one| {
            (
                [0, 1, 2].map(|i| a[i].min(one.min[i])),
                [0, 1, 2].map(|i| b[i].max(one.max[i])),
            )
        });
        all.push(boxed(s, failed.map_or(Ok(around), Err)));
    }
    let get = |id: &str| {
        let found = all.iter().find(|s| s.id == id);
        found.ok_or_else(|| bad(format!("no solid is called `{id}`")))
    };
    let mut answers = Vec::new();
    for ask in &request.asks {
        answers.push(match ask {
            SolidAsk::Meetings { pairs } => {
                let two: Vec<(&Placed<'_>, &Placed<'_>)> = match pairs {
                    Some(pairs) => (pairs.iter())
                        .map(|[a, b]| Ok((get(a)?, get(b)?)))
                        .collect::<Result<_, CadError>>()?,
                    None => (all.iter().enumerate())
                        .flat_map(|(i, a)| all[i + 1..].iter().map(move |b| (a, b)))
                        .collect(),
                };
                let told = two.into_iter().map(|(a, b)| Meeting {
                    solids: [a.id.to_owned(), b.id.to_owned()],
                    how: meets(a, b),
                });
                SolidAnswer::Meetings(told.collect())
            }
            SolidAsk::BoreFit { solid, bore } => match get(solid)?.placed() {
                Err(why) => SolidAnswer::NotChecked(why),
                Ok(around) => match fit(around, bore) {
                    Some(f) => SolidAnswer::Fit(f),
                    None => SolidAnswer::NotChecked(format!("nothing of `{solid}`{NOT_IN_BORE}")),
                },
            },
            SolidAsk::Openings { solid, reach, .. } => {
                let s = get(solid)?;
                match &s.own {
                    Err(why) => SolidAnswer::NotChecked(why.clone()),
                    Ok(own) => SolidAnswer::Openings(vec![hole(&all, s, *own, *reach)]),
                }
            }
            SolidAsk::ThinnestWall { solid } => {
                let s = get(solid)?;
                match (&s.own, s.placed()) {
                    (Err(why), _) => SolidAnswer::NotChecked(why.clone()),
                    (_, Err(why)) => SolidAnswer::NotChecked(why),
                    (Ok((from, to)), Ok((min, max))) => {
                        let k = (0..3).fold(0, |a, b| {
                            if to[b] - from[b] < to[a] - from[a] {
                                b
                            } else {
                                a
                            }
                        });
                        let mut across = *from;
                        across[k] = to[k];
                        SolidAnswer::Wall(ThinWall {
                            thickness: to[k] - from[k],
                            between: [s.put(*from), s.put(across)],
                            faces: ["start".to_owned(), "end".to_owned()],
                            min,
                            max,
                        })
                    }
                }
            }
        });
    }
    Ok(SolidsChecked { answers })
}

/// `None`: nothing of it is between the ends of the bore.
fn fit((min, max): Box3, bore: &Bore) -> Option<BoreFit> {
    let along = [0, 1, 2].map(|i| bore.to[i] - bore.from[i]);
    let length = along.iter().map(|d| d * d).sum::<f64>().sqrt();
    let (mut far, mut at) = (-1.0, min);
    let mut ends = [0.0f64; 2];
    let mut reach = (f64::INFINITY, f64::NEG_INFINITY);
    for bits in 0..8usize {
        let p = [0, 1, 2].map(|i| if bits >> i & 1 == 1 { max[i] } else { min[i] });
        let from: [f64; 3] = [0, 1, 2].map(|i| p[i] - bore.from[i]);
        let x = (0..3).map(|i| from[i] * along[i]).sum::<f64>() / length;
        let r = (from.iter().map(|d| d * d).sum::<f64>() - x * x)
            .max(0.0)
            .sqrt();
        reach = (reach.0.min(x), reach.1.max(x));
        ends = [ends[0].max(-x), ends[1].max(x - length)];
        if r > far {
            (far, at) = (r, p);
        }
    }
    (reach.0 < length && reach.1 > 0.0).then_some(BoreFit {
        clearance: bore.radius - far,
        at,
        beyond: ends,
    })
}

fn hole(all: &[Placed<'_>], s: &Placed<'_>, (min, max): Box3, reach: f64) -> Opening {
    let middle = [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0];
    let up = s.pose.map(|r| r[2]);
    let end = |z: f64, way: f64| {
        let at = s.put([middle[0], middle[1], z]);
        let out = up.map(|u| way * u + 0.0);
        let far = [0, 1, 2].map(|i| at[i] + reach * out[i]);
        // A square pin beside a round one.
        let pin = (
            [0, 1, 2].map(|i| at[i].min(far[i]) - 1.0),
            [0, 1, 2].map(|i| at[i].max(far[i]) + 1.0),
        );
        let mut covers = Vec::new();
        let mut not_checked = Vec::new();
        for other in all.iter().filter(|o| o.id != s.id) {
            match other.placed() {
                Err(why) => not_checked.push(why),
                Ok(around) => {
                    let (low, high) = shared(pin, around);
                    if (0..3).all(|i| high[i] - low[i] > 1e-9) {
                        covers.push(Cover {
                            solid: other.id.to_owned(),
                            volume: (0..3).map(|i| high[i] - low[i]).product(),
                            gap: 0.0,
                        });
                    }
                }
            }
        }
        OpeningEnd {
            at,
            out,
            covers,
            not_checked,
        }
    };
    Opening {
        faces: vec!["side".to_owned()],
        diameter: 4.0,
        ends: [end(min[2], -1.0), end(max[2], 1.0)],
    }
}
