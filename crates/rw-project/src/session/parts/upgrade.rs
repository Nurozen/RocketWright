//! What another CAD version's part comes out as with this one (R12.2), for
//! whoever has to decide whether to take it.
//!
//! The row of a part stays what it was until somebody accepts the new one
//! ([`super::Session::accept_rebuilt`]). What is said here is a list of
//! differences beyond the tolerance (R12.4), so an empty list is agreement.

use std::collections::BTreeSet;

use rw_api::{PartUpgrade, PartUpgradeResult};
use rw_model::PartRow;
use rw_model::parts::rounded;
use rw_part::document::PartDoc;
use rw_part::worker::{FeatureStatus, PartBuilt};

/// Of a length, in m: 1e-4 mm.
const NEAR: f64 = 1e-7;
/// Of a volume, as a part of it.
const VOLUME: f64 = 1e-7;
/// Of a direction, which has no unit.
const TURN: f64 = 1e-6;
/// The most names a message lists.
const LISTED: usize = 4;

/// What this kernel makes of a part another one built.
#[derive(Debug, Clone, PartialEq)]
pub struct Rebuilt {
    /// `None` when it cannot build it: there is nothing to accept then.
    pub row: Option<PartRow>,
    /// What is not as it was, or why it cannot be built.
    pub changes: Vec<String>,
}

fn near(a: [f64; 3], b: [f64; 3], by: f64) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() <= by)
}

/// `[1, 2.5, 0]`, in mm.
fn mm(v: [f64; 3]) -> String {
    let v = v.map(|x| (x * 1e9).round() / 1e6 + 0.0);
    format!("[{}, {}, {}]", v[0], v[1], v[2])
}

/// What two kernels do not agree on (R12.4): the same bodies and names, the
/// volume to 1e-7 of itself, the centre and the box to 1e-4 mm. And the mate
/// frames as near: a part sits by those where it is mounted, and they are in no
/// other number.
pub(super) fn differences(was: &PartRow, now: &PartRow) -> Vec<String> {
    let mut out = Vec::new();
    if was.bodies != now.bodies {
        out.push(format!("bodies {}, were {}", now.bodies, was.bodies));
    }
    if (was.volume - now.volume).abs() > VOLUME * was.volume.abs().max(now.volume.abs()) {
        let by = rounded((now.volume / was.volume - 1.0) * 100.0, 3);
        let by = match by.is_finite() {
            true => format!(" ({by:+}%)"),
            false => String::new(),
        };
        let mm3 = |v: f64| rounded(v * 1e9, 10);
        out.push(format!(
            "volume {} mm^3, was {} mm^3{by}",
            mm3(now.volume),
            mm3(was.volume)
        ));
    }
    if !near(was.center, now.center, NEAR) {
        out.push(format!(
            "centre {} mm, was {} mm",
            mm(now.center),
            mm(was.center)
        ));
    }
    if !near(was.min, now.min, NEAR) || !near(was.max, now.max, NEAR) {
        out.push(format!(
            "box {} to {} mm, was {} to {} mm",
            mm(now.min),
            mm(now.max),
            mm(was.min),
            mm(was.max)
        ));
    }
    let frames: BTreeSet<&String> = was.frames.keys().chain(now.frames.keys()).collect();
    for f in frames {
        out.extend(match (was.frames.get(f), now.frames.get(f)) {
            (Some(a), Some(b)) => {
                let same =
                    near(a.origin, b.origin, NEAR) && near(a.x, b.x, TURN) && near(a.z, b.z, TURN);
                let moved = format!(
                    "mate frame `{f}` at {} mm, was {} mm",
                    mm(b.origin),
                    mm(a.origin)
                );
                let turned = format!("mate frame `{f}` is turned");
                match near(a.origin, b.origin, NEAR) {
                    _ if same => None,
                    true => Some(turned),
                    false => Some(moved),
                }
            }
            (None, _) => Some(format!("mate frame `{f}` is new")),
            (_, None) => Some(format!("mate frame `{f}` is gone")),
        });
    }
    if was.names != now.names {
        out.push(match was.names.count == now.names.count {
            true => format!(
                "of the {} names of its faces, edges and corners not all are the same",
                now.names.count
            ),
            false => format!(
                "{} names of faces, edges and corners, were {}",
                now.names.count, was.names.count
            ),
        });
    }
    out
}

/// [`differences`], with which names and which features where that is known.
/// `was` is the build the old row is from, if it is still at hand.
pub(super) fn explained(
    rows: (&PartRow, &PartRow),
    was: Option<&PartBuilt>,
    now: &PartBuilt,
    doc: Option<&PartDoc>,
) -> Vec<String> {
    let mut out = differences(rows.0, rows.1);
    if out.is_empty() {
        return out;
    }
    if let Some(was) = was
        && rows.0.names != rows.1.names
    {
        let of = |b: &PartBuilt| -> BTreeSet<String> {
            b.named.iter().map(|n| n.name.clone()).collect()
        };
        let (a, b) = (of(was), of(now));
        out.extend(some(a.difference(&b)).map(|n| format!("names that are gone: {n}")));
        out.extend(some(b.difference(&a)).map(|n| format!("names that are new: {n}")));
    }
    let failed = |b: &PartBuilt, id: &str| {
        (b.features.iter()).any(|f| f.id == id && f.status == FeatureStatus::Failed)
    };
    for f in &now.features {
        if f.status != FeatureStatus::Failed || was.is_some_and(|w| failed(w, &f.id)) {
            continue;
        }
        let name = doc.and_then(|d| d.features.iter().find(|x| x.id == f.id));
        let name = name.map_or(&f.id, |x| &x.name);
        let why = f.message.as_deref().unwrap_or("it cannot be built");
        out.push(format!("`{name}` fails: {why}"));
    }
    out
}

/// The first of `names`, and how many more there are; `None` for none.
fn some<'n>(names: impl Iterator<Item = &'n String>) -> Option<String> {
    let names: Vec<String> = names.map(|n| format!("`{n}`")).collect();
    let more = names.len().saturating_sub(LISTED);
    let listed = names[..names.len() - more].join(", ");
    match (names.len(), more) {
        (0, _) => None,
        (_, 0) => Some(listed),
        _ => Some(format!("{listed} and {more} more")),
    }
}

/// `v0.77.0@9f5429a5+0f3a91c2d4e5.1`: enough of a pin to tell two apart. What is
/// ours of it stays whole: it alone may be the difference. A row from before it
/// was in the pin has none.
fn short(pin: &str) -> String {
    let Some((version, commit)) = pin.split_once('@') else {
        return pin.to_owned();
    };
    let (commit, ours) = commit.split_at(commit.find('+').unwrap_or(commit.len()));
    let commit: String = commit.chars().take(8).collect();
    format!("{version}@{commit}{ours}")
}

/// The rows of one part as this kernel finds them, each with the component that
/// places it so (`None` for the document as it is).
pub(super) fn report<'r>(
    pin: &str,
    rows: impl Iterator<Item = (Option<&'r str>, &'r PartRow, Look<'r>)>,
) -> Option<PartUpgrade> {
    let mut out: Option<PartUpgrade> = None;
    // A component that gives no value of its own has the row of the document.
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for (at, row, look) in rows.filter(|(_, r, _)| r.pin != pin) {
        if !seen.insert(&row.key) {
            continue;
        }
        let (result, changes) = match look {
            Look::NotYet => (PartUpgradeResult::Waiting, &[][..]),
            Look::Agrees => (PartUpgradeResult::Agrees, &[][..]),
            Look::Rebuilt(r) => {
                let result = match r.row {
                    Some(_) => PartUpgradeResult::Differs,
                    None => PartUpgradeResult::CannotBuild,
                };
                (result, r.changes.as_slice())
            }
        };
        let up = out.get_or_insert_with(|| PartUpgrade {
            built_with: row.pin.clone(),
            now: pin.to_owned(),
            result,
            changes: Vec::new(),
        });
        // The worst of them, in the order of the enum.
        up.result = up.result.max(result);
        for c in changes {
            let c = match at {
                Some(at) => format!("as `{at}` places it: {c}"),
                None => c.clone(),
            };
            if up.changes.len() < 40 {
                up.changes.push(c);
            }
        }
    }
    out
}

/// What is known of a row another kernel made.
#[derive(Debug, Clone, Copy)]
pub(super) enum Look<'r> {
    NotYet,
    Agrees,
    Rebuilt(&'r Rebuilt),
}

/// Why a part is not what this kernel makes of it.
pub(super) fn message(held: Option<&str>, pin: &str, r: &Rebuilt) -> String {
    let held = held.map_or_else(|| "another one".to_owned(), short);
    let what = r.changes.join("; ");
    match r.row {
        Some(_) => format!(
            "The numbers kept with it are those of the CAD kernel {held}. {} makes: {what}. \
             `accept_rebuilt` takes them",
            short(pin)
        ),
        None => format!(
            "The CAD kernel {} cannot build it, and the numbers of {held} are kept: {what}",
            short(pin)
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use rw_model::{PartFrame, PartNames};

    fn row() -> PartRow {
        let frame = PartFrame {
            origin: [0.0, 0.0, 0.01],
            x: [1.0, 0.0, 0.0],
            z: [0.0, 0.0, 1.0],
        };
        PartRow {
            key: "k".into(),
            pin: "v1@0123456789".into(),
            inputs: BTreeMap::new(),
            bodies: 1,
            volume: 3.0e-5,
            area: 9.0e-3,
            center: [0.0541, 0.0, 0.0],
            inertia: [0.0; 6],
            min: [0.0; 3],
            max: [0.1082, 0.02, 0.01],
            frames: BTreeMap::from([("f7".to_owned(), frame)]),
            looks: Vec::new(),
            names: PartNames {
                count: 3,
                hash: "n".into(),
            },
        }
    }

    fn with(edit: impl Fn(&mut PartRow)) -> Vec<String> {
        let mut r = row();
        edit(&mut r);
        differences(&row(), &r)
    }

    #[test]
    fn kernels_agree_within_the_tolerance() {
        assert_eq!(with(|_| {}), [""; 0]);
        assert_eq!(with(|r| r.volume *= 1.0 + 5e-8), [""; 0]);
        assert_eq!(with(|r| r.max[0] += 5e-8), [""; 0]);
        assert_eq!(with(|r| r.center[1] = 9e-8), [""; 0]);
    }

    #[test]
    fn each_difference_is_told_by_itself() {
        assert_eq!(
            with(|r| r.volume *= 1.01),
            ["volume 30300 mm^3, was 30000 mm^3 (+1%)"]
        );
        assert_eq!(with(|r| r.volume *= 1.0 + 1e-6).len(), 1);
        assert_eq!(
            with(|r| r.max[0] += 5e-7),
            ["box [0, 0, 0] to [108.2005, 20, 10] mm, was [0, 0, 0] to [108.2, 20, 10] mm"]
        );
        assert_eq!(
            with(|r| r.center[2] = 0.001),
            ["centre [54.1, 0, 1] mm, was [54.1, 0, 0] mm"]
        );
        assert_eq!(with(|r| r.bodies = 2), ["bodies 2, were 1"]);
        assert_eq!(
            with(|r| r.names.count = 4),
            ["4 names of faces, edges and corners, were 3"]
        );
        assert_eq!(
            with(|r| r.names.hash = "m".into()),
            ["of the 3 names of its faces, edges and corners not all are the same"]
        );
        let turn = |r: &mut PartRow| r.frames.get_mut("f7").unwrap().z = [0.0, 1.0, 0.0];
        assert_eq!(with(turn), ["mate frame `f7` is turned"]);
        assert_eq!(with(|r| r.frames.clear()), ["mate frame `f7` is gone"]);
    }

    #[test]
    fn a_report_says_the_worst_of_a_part_and_where() {
        let row = row();
        let placed = PartRow {
            key: "k2".into(),
            ..row.clone()
        };
        let bad = Rebuilt {
            row: Some(row.clone()),
            changes: vec!["bodies 2, were 1".into()],
        };
        let of = |rows: Vec<(Option<&'static str>, Look<'_>)>, pin: &str| {
            report(
                pin,
                rows.into_iter()
                    .map(|(at, l)| (at, at.map_or(&row, |_| &placed), l)),
            )
        };
        assert_eq!(of(vec![(None, Look::NotYet)], "v1@0123456789"), None);
        let up = of(
            vec![(None, Look::Agrees), (Some("near"), Look::Rebuilt(&bad))],
            "v2",
        )
        .unwrap();
        assert_eq!(up.result, PartUpgradeResult::Differs);
        assert_eq!(
            (up.built_with.as_str(), up.now.as_str()),
            (row.pin.as_str(), "v2")
        );
        assert_eq!(up.changes, ["as `near` places it: bodies 2, were 1"]);
        let waits = of(
            vec![(None, Look::Agrees), (Some("near"), Look::NotYet)],
            "v2",
        );
        assert_eq!(waits.unwrap().result, PartUpgradeResult::Waiting);
    }

    #[test]
    fn a_short_pin_still_tells_two_apart() {
        assert_eq!(short("v1@0123456789"), "v1@01234567");
        assert_eq!(short("v1@0123456789+0f3a.2"), "v1@01234567+0f3a.2");
        assert_eq!(short("v1@012"), "v1@012");
        assert_eq!(short("unpinned"), "unpinned");
    }

    #[test]
    fn a_long_list_of_names_is_cut() {
        let names: Vec<String> = (0..6).map(|i| format!("f{i}")).collect();
        assert_eq!(some(names[..1].iter()).unwrap(), "`f0`");
        assert_eq!(
            some(names.iter()).unwrap(),
            "`f0`, `f1`, `f2`, `f3` and 2 more"
        );
        assert_eq!(some([].iter()), None);
    }
}
