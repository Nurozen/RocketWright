//! The cubic spline of a program, as the pieces the kernel takes.
//!
//! The rules are those of `rw_solid::brep`, "spline": pass through the fit
//! points at their parameters, stay within the tolerance of the polyline through
//! all the samples, and take in more samples where it does not.

use rw_part::worker::ProgramPoint as P;

/// How often the chord between two samples may be halved.
const HALVINGS: usize = 10;

/// The samples of one curve, in the order of their parameters.
#[derive(Clone, Debug)]
pub struct Samples {
    points: Vec<(f64, P)>,
    /// Which of them the spline goes through.
    fit: Vec<bool>,
    halved: Vec<usize>,
    tol: f64,
    dev: f64,
}

/// A piece: its ends and the two points that give its slopes there.
pub type Piece = [P; 4];

fn mix(a: P, b: P, t: f64) -> P {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

fn apart(a: P, b: P) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

pub fn at(p: &Piece, t: f64) -> P {
    let [a, b, c] = [mix(p[0], p[1], t), mix(p[1], p[2], t), mix(p[2], p[3], t)];
    mix(mix(a, b, t), mix(b, c, t), t)
}

/// How far `p` is from the chord from `a` to `b`.
fn off_chord(p: P, a: P, b: P) -> f64 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let l = d[0] * d[0] + d[1] * d[1];
    let t = if l > 0.0 {
        (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / l).clamp(0.0, 1.0)
    } else {
        0.0
    };
    apart(p, mix(a, b, t))
}

impl Samples {
    /// # Errors
    /// When the lists do not belong together.
    pub fn new(
        fit: (&[P], &[f64]),
        check: (&[P], &[f64]),
        (tol, dev): (f64, f64),
    ) -> Result<Samples, String> {
        let pair = |(p, t): (&[P], &[f64]), is: bool| {
            let all: Vec<(f64, P, bool)> = (t.iter().zip(p)).map(|(t, p)| (*t, *p, is)).collect();
            (p.len() == t.len()).then_some(all)
        };
        let (Some(mut all), Some(check)) = (pair(fit, true), pair(check, false)) else {
            return Err("a spline whose points and parameters differ in number".to_owned());
        };
        all.extend(check);
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        let rising = all.windows(2).all(|w| w[0].0 < w[1].0);
        let ends = all.first().is_some_and(|a| a.2) && all.last().is_some_and(|a| a.2);
        if all.len() < 2 || !rising || !ends {
            return Err("a spline whose parameters do not rise".to_owned());
        }
        if dev >= tol {
            return Err("a spline sampled no finer than its tolerance".to_owned());
        }
        Ok(Samples {
            fit: all.iter().map(|a| a.2).collect(),
            halved: vec![0; all.len()],
            points: all.into_iter().map(|a| (a.0, a.1)).collect(),
            tol,
            dev,
        })
    }

    fn knots(&self) -> Vec<usize> {
        (0..self.points.len()).filter(|i| self.fit[*i]).collect()
    }

    fn pieces(&self) -> Vec<Piece> {
        let knots = self.knots();
        let t: Vec<f64> = knots.iter().map(|k| self.points[*k].0).collect();
        let along = [0, 1].map(|c| {
            let y: Vec<f64> = knots.iter().map(|k| self.points[*k].1[c]).collect();
            cubic(&t, &y)
        });
        (0..knots.len() - 1)
            .map(|i| [0, 1, 2, 3].map(|k| [along[0][i][k], along[1][i][k]]))
            .collect()
    }

    /// The knots after which the spline strays: between them it needs another.
    /// `beyond` says of a point that it may not be there.
    fn misses(&self, beyond: &dyn Fn(P) -> bool) -> Vec<usize> {
        let (knots, pieces) = (self.knots(), self.pieces());
        let mut out = Vec::new();
        for (i, piece) in pieces.iter().enumerate() {
            let (from, to) = (knots[i], knots[i + 1]);
            let (t0, t1) = (self.points[from].0, self.points[to].0);
            let of = |t: f64| at(piece, (t - t0) / (t1 - t0));
            let held = (from + 1..to).all(|k| {
                // The nearest point of the spline is close to where it passes
                // the parameter, so looking a little to both sides finds it.
                let (t, p) = self.points[k];
                let (a, b) = (self.points[k - 1].0 - t, self.points[k + 1].0 - t);
                let near = (-8..=8).map(|s: i32| {
                    let side = if s < 0 { -a } else { b };
                    apart(of(t + f64::from(s) / 16.0 * side), p)
                });
                near.fold(f64::INFINITY, f64::min) <= self.tol
            });
            let close = (from..to).all(|k| {
                let (a, b) = (self.points[k].0, self.points[k + 1].0);
                [0.25, 0.5, 0.75].into_iter().all(|s| {
                    let p = of(a + (b - a) * s);
                    let last = self.points.len() - 1;
                    let chords = k.saturating_sub(2)..(k + 3).min(last);
                    let off = chords
                        .map(|c| off_chord(p, self.points[c].1, self.points[c + 1].1))
                        .fold(f64::INFINITY, f64::min);
                    off <= self.tol - self.dev && !beyond(p)
                })
            });
            if !held || !close {
                out.push(from);
            }
        }
        out
    }

    /// One more point between the knot `from` and the next.
    fn refine(&mut self, from: usize) -> Result<(), String> {
        let to = (from + 1..self.points.len())
            .find(|k| self.fit[*k])
            .ok_or("a spline that ends in the air")?;
        if to - from > 1 {
            self.fit[from + (to - from) / 2] = true;
            return Ok(());
        }
        let (a, b) = (self.points[from], self.points[to]);
        let t = 0.5 * (a.0 + b.0);
        let halved = self.halved[from] + 1;
        if halved > HALVINGS || t <= a.0 || t >= b.0 {
            return Err("a spline that will not follow its points".to_owned());
        }
        self.points.insert(to, (t, mix(a.1, b.1, 0.5)));
        self.fit.insert(to, true);
        self.halved.insert(to, halved);
        self.halved[from] = halved;
        Ok(())
    }
}

/// The highest degree the kernel takes in one piece.
pub const DEGREE: usize = 9;

impl Samples {
    /// The samples as one curve without knots, within `share` of the tolerance,
    /// or nothing when none of a degree the kernel takes comes that near: its
    /// points of control.
    pub fn single(&self, share: f64) -> Option<Vec<P>> {
        let (first, last) = (self.points.first()?, self.points.last()?);
        let within = share * (self.tol - self.dev);
        let t: Vec<f64> = (self.points.iter())
            .map(|p| (p.0 - first.0) / (last.0 - first.0))
            .collect();
        // What is left after the straight line between the ends, so that they
        // stay where they are.
        let rest: Vec<P> = (t.iter().zip(&self.points))
            .map(|(t, p)| {
                let q = mix(first.1, last.1, *t);
                [p.1[0] - q[0], p.1[1] - q[1]]
            })
            .collect();
        (3..=DEGREE).take_while(|n| 2 * n <= t.len()).find_map(|n| {
            let bent = polynomial(&t, &rest, n);
            let mut points: Vec<P> = (0..=n)
                .map(|j| {
                    let q = mix(first.1, last.1, j as f64 / n as f64);
                    [q[0] + bent[j][0], q[1] + bent[j][1]]
                })
                .collect();
            // `bent` is nothing there but for the last digits of its sums, and
            // the next piece of the outline starts at the last of these.
            (points[0], points[n]) = (first.1, last.1);
            let near = |(t, p): (&f64, &(f64, P))| apart(control(&points, *t), p.1) <= within;
            t.iter().zip(&self.points).all(near).then_some(points)
        })
    }
}

/// The point at `t` of the curve with these points of control.
pub fn control(points: &[P], t: f64) -> P {
    let mut p = points.to_vec();
    while p.len() > 1 {
        p = p.windows(2).map(|w| mix(w[0], w[1], t)).collect();
    }
    p.first().copied().unwrap_or([f64::NAN; 2])
}

/// The polynomial of degree `n` that is nothing at 0 and 1 and nearest to `y`
/// at `t`, as points of control.
fn polynomial(t: &[f64], y: &[P], n: usize) -> Vec<P> {
    // Columns `t (1 - t) T(k)` made square to each other, each with its own
    // polynomial by powers of `t`.
    let mut columns: Vec<(Vec<f64>, Vec<f64>)> = Vec::new();
    let mut cheb: Vec<Vec<f64>> = vec![vec![1.0], vec![-1.0, 2.0]];
    let times = |a: &[f64], b: &[f64]| {
        let mut out = vec![0.0; a.len() + b.len() - 1];
        for (i, x) in a.iter().enumerate() {
            for (j, z) in b.iter().enumerate() {
                out[i + j] += x * z;
            }
        }
        out
    };
    let value = |p: &[f64], t: f64| p.iter().rev().fold(0.0, |s, c| s * t + c);
    let mut out = [vec![0.0; n + 1], vec![0.0; n + 1]];
    for k in 0..n - 1 {
        if cheb.len() <= k {
            let mut next = times(&cheb[k - 1], &[-2.0, 4.0]);
            for (i, c) in cheb[k - 2].iter().enumerate() {
                next[i] -= c;
            }
            cheb.push(next);
        }
        let mut powers = times(&cheb[k], &[0.0, 1.0, -1.0]);
        powers.resize(n + 1, 0.0);
        let mut column: Vec<f64> = t.iter().map(|t| value(&powers, *t)).collect();
        for _ in 0..2 {
            for (c, p) in &columns {
                let along: f64 = c.iter().zip(&column).map(|(a, b)| a * b).sum();
                (column.iter_mut().zip(c)).for_each(|(a, b)| *a -= along * b);
                (powers.iter_mut().zip(p)).for_each(|(a, b)| *a -= along * b);
            }
        }
        let long = column.iter().map(|c| c * c).sum::<f64>().sqrt();
        if long < 1e-12 {
            continue;
        }
        column
            .iter_mut()
            .chain(&mut powers)
            .for_each(|c| *c /= long);
        for (c, sum) in out.iter_mut().enumerate() {
            let along: f64 = column.iter().zip(y).map(|(a, y)| a * y[c]).sum();
            (sum.iter_mut().zip(&powers)).for_each(|(s, p)| *s += along * p);
        }
        columns.push((column, powers));
    }
    let choose = |n: usize, k: usize| (0..k).fold(1.0, |c, i| c * (n - i) as f64 / (i + 1) as f64);
    (0..=n)
        .map(|j| {
            [0, 1].map(|c| {
                (0..=j)
                    .map(|i| choose(j, i) / choose(n, i) * out[c][i])
                    .sum()
            })
        })
        .collect()
}

/// The pieces of every spline in `all`, which share their parameters and so
/// their knots: one curve, or one side of a loft in each of its sections.
///
/// # Errors
/// When a spline cannot be held to its tolerance.
pub fn fit(all: &mut [Samples], beyond: &dyn Fn(P) -> bool) -> Result<Vec<Vec<Piece>>, String> {
    loop {
        let mut wrong: Vec<usize> = all.iter().flat_map(|s| s.misses(beyond)).collect();
        wrong.sort_unstable();
        wrong.dedup();
        if wrong.is_empty() {
            return Ok(all.iter().map(Samples::pieces).collect());
        }
        // From the last on, so that the places of the others stay.
        for from in wrong.into_iter().rev() {
            for s in all.iter_mut() {
                s.refine(from)?;
            }
        }
    }
}

/// The cubic through `y` at `t` whose third derivative does not jump at the
/// second and the last but one, as four values a piece. Two points give a line,
/// three a parabola.
fn cubic(t: &[f64], y: &[f64]) -> Vec<[f64; 4]> {
    let n = t.len();
    let h: Vec<f64> = t.windows(2).map(|w| w[1] - w[0]).collect();
    let slope: Vec<f64> = (0..n - 1).map(|i| (y[i + 1] - y[i]) / h[i]).collect();
    let mut bend = vec![0.0; n];
    if n == 3 {
        bend = vec![2.0 * (slope[1] - slope[0]) / (h[0] + h[1]); 3];
    } else if n > 3 {
        // One equation for each inner point: below, on and above the diagonal.
        let mut row: Vec<[f64; 4]> = (1..n - 1)
            .map(|i| {
                let right = 6.0 * (slope[i] - slope[i - 1]);
                [h[i - 1], 2.0 * (h[i - 1] + h[i]), h[i], right]
            })
            .collect();
        let last = row.len() - 1;
        let (a, b) = (h[0], h[1]);
        row[0][1] += a * (1.0 + a / b);
        row[0][2] -= a * a / b;
        let (a, b) = (h[n - 2], h[n - 3]);
        row[last][1] += a * (1.0 + a / b);
        row[last][0] -= a * a / b;
        for i in 1..row.len() {
            let k = row[i][0] / row[i - 1][1];
            row[i][1] -= k * row[i - 1][2];
            row[i][3] -= k * row[i - 1][3];
        }
        for i in (0..row.len()).rev() {
            let above = if i == last {
                0.0
            } else {
                row[i][2] * bend[i + 2]
            };
            bend[i + 1] = (row[i][3] - above) / row[i][1];
        }
        bend[0] = bend[1] - (bend[2] - bend[1]) * h[0] / h[1];
        bend[n - 1] = bend[n - 2] + (bend[n - 2] - bend[n - 3]) * h[n - 2] / h[n - 3];
    }
    (0..n - 1)
        .map(|i| {
            let first = slope[i] - h[i] * (2.0 * bend[i] + bend[i + 1]) / 6.0;
            let last = slope[i] + h[i] * (bend[i] + 2.0 * bend[i + 1]) / 6.0;
            [
                y[i],
                y[i] + first * h[i] / 3.0,
                y[i + 1] - last * h[i] / 3.0,
                y[i + 1],
            ]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cubic_is_found_again() {
        let f = |t: f64| 1.0 - 2.0 * t + 0.5 * t * t + 0.25 * t * t * t;
        for n in [4, 5, 9] {
            let t: Vec<f64> = (0..n).map(|i| f64::from(i * i) / 10.0).collect();
            let y: Vec<f64> = t.iter().map(|t| f(*t)).collect();
            for (i, p) in cubic(&t, &y).iter().enumerate() {
                let piece = p.map(|v| [v, 0.0]);
                let mid = at(&piece, 0.3)[0];
                let want = f(t[i] + 0.3 * (t[i + 1] - t[i]));
                assert!((mid - want).abs() < 1e-12, "{n} points, piece {i}");
            }
        }
    }

    #[test]
    fn three_points_give_a_parabola() {
        let p = cubic(&[0.0, 1.0, 3.0], &[0.0, 1.0, 9.0]);
        assert!((at(&p[1].map(|v| [v, 0.0]), 0.5)[0] - 4.0).abs() < 1e-12);
    }

    #[test]
    fn a_curve_of_one_piece_is_found() {
        let of = |t: f64| [90.0 * t * t, 5.0 * t - 3.0 * t.powi(2) + 2.0 * t.powi(8)];
        let t: Vec<f64> = (0..=40).map(|i| f64::from(i) / 40.0).collect();
        let p: Vec<P> = t.iter().map(|t| of(*t)).collect();
        let s = Samples::new((&p, &t), (&[], &[]), (0.01, 0.004)).unwrap();
        let one = s.single(1e-6).unwrap();
        assert_eq!(one.len(), 9);
        assert!(apart(control(&one, 0.77), of(0.77)) < 1e-8);
        assert_eq!((one[0], one[8]), (p[0], p[40]));
    }

    #[test]
    fn a_sample_the_spline_misses_becomes_a_knot() {
        // A bump between the knots that three points do not show.
        let y = |t: f64| (-(t - 2.5) * (t - 2.5) * 4.0).exp();
        let t: Vec<f64> = (0..=16).map(|i| f64::from(i) / 4.0).collect();
        let (knots, others): (Vec<f64>, Vec<f64>) =
            t.iter().partition(|t| t.rem_euclid(2.0) == 0.0);
        let at_all = |t: &[f64]| t.iter().map(|t| [*t, y(*t)]).collect::<Vec<P>>();
        let s = Samples::new(
            (&at_all(&knots), &knots),
            (&at_all(&others), &others),
            (0.05, 0.03),
        );
        let pieces = fit(&mut [s.unwrap()], &|_| false).unwrap().remove(0);
        assert!(pieces.len() > 4);
        for p in &pieces {
            let p = at(p, 0.5);
            assert!((p[1] - y(p[0])).abs() < 0.06, "{p:?}");
        }
    }
}
