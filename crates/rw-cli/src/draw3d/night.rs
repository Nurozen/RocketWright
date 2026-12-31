//! The picture at night: dark but for what gives off light, and lit by that.
//! A picture and not a brightness calculation: how much light falls on a
//! surface is set by eye, as it is in the app's Night look (`night.ts`). No
//! lamp casts a shadow; one that is flat shines to its own side only.

use rw_api::SceneStyle;

use super::{Rgb, Seen};

/// What is left of the studio's light.
pub(super) const AMBIENT: f32 = 0.11;
/// And of what is drawn in place of material: the hatching of a cut.
pub(super) const DRAWN: f32 = 0.30;
/// The backdrop, linear.
pub(super) const DARK: Rgb = [0.0033, 0.0042, 0.0050];
/// Light that falls on surfaces, over what the emitting faces send out.
const SPILL: f32 = 22.0;
/// Lamps at most; each is worked out at every sample.
const LAMPS: usize = 24;
/// Faces whose directions differ by more than this cosine are other lamps.
const ALIKE: f64 = 0.9;
/// Pixels to one cell of the glow, along each side.
pub(super) const CELL: usize = 4;
/// How far the glow reaches, over the picture's height, and how strong it is.
const GLOW: [(f64, f32); 2] = [(0.010, 0.55), (0.045, 0.75)];

/// Emitting faces of one thing that look the same way, as a line that shines.
/// Lengths are mm along the picture's own axes: right, up, to the eye.
struct Lamp {
    ends: [[f64; 3]; 2],
    /// Where it shines; none: all round.
    way: Option<[f64; 3]>,
    color: Rgb,
    /// Area times strength, mm².
    power: f64,
}

/// The lamps of a picture, and how its samples lie in mm.
pub(super) struct Night {
    lamps: Vec<Lamp>,
    half: [f64; 2],
    scale: f64,
}

/// Emitting triangles that look the same way, as they are gathered.
#[derive(Default)]
struct Group {
    normal: [f64; 3],
    area: f64,
    power: f64,
    color: [f64; 3],
    points: Vec<[f64; 3]>,
}

impl Night {
    /// `points` of `seen` are in samples; `half` is the middle of the picture
    /// and `scale` the samples to a mm.
    pub(super) fn of(seen: &[Seen<'_>], half: [f64; 2], scale: f64) -> Night {
        let mut night = Night {
            lamps: Vec::new(),
            half,
            scale,
        };
        for s in seen {
            night.gather(s);
        }
        let sum = |l: &[Lamp]| l.iter().map(|l| l.power).sum::<f64>();
        let all = sum(&night.lamps);
        (night.lamps).sort_by(|a, b| b.power.total_cmp(&a.power));
        night.lamps.truncate(LAMPS);
        // Those that are kept carry the light of the rest.
        let kept = sum(&night.lamps);
        for l in &mut night.lamps {
            l.power *= all / kept;
        }
        night
    }

    fn mm(&self, p: [f64; 3]) -> [f64; 3] {
        [
            (p[0] - self.half[0]) / self.scale,
            (self.half[1] - p[1]) / self.scale,
            p[2],
        ]
    }

    fn gather(&mut self, s: &Seen<'_>) {
        let mut groups: Vec<Group> = Vec::new();
        let faces: Vec<(std::ops::Range<u32>, u16)> = match s.mesh.faces.is_empty() {
            true => vec![(0..s.mesh.triangles.len() as u32, 0)],
            false => (s.mesh.faces.iter().zip(&s.faces))
                .map(|(f, look)| (f.triangles.clone(), *look))
                .collect(),
        };
        for (range, look) in faces {
            let glow = s.looks[look as usize].glow.map(f64::from);
            let strength = glow.into_iter().fold(0.0, f64::max);
            if strength <= 0.0 || s.looks[look as usize].style == SceneStyle::StandIn {
                continue;
            }
            let mut g = Group::default();
            for tri in s
                .mesh
                .triangles
                .iter()
                .take(range.end as usize)
                .skip(range.start as usize)
            {
                let p = tri.map(|i| self.mm(s.points[i as usize]));
                let n = super::cross(sub(p[1], p[0]), sub(p[2], p[0])).map(|v| 0.5 * v);
                let area = super::dot(n, n).sqrt();
                g.area += area;
                g.power += area * strength;
                for k in 0..3 {
                    g.normal[k] += n[k];
                    g.color[k] += area * glow[k];
                }
                g.points.extend(p);
            }
            let mut like = groups.iter_mut().filter(|o| alike(o, &g));
            match like.next() {
                Some(o) => o.join(g),
                None => groups.push(g),
            }
        }
        self.lamps
            .extend(groups.into_iter().filter_map(Group::lamp));
    }

    /// The light the lamps throw on a surface at a sample. A clear one is lit
    /// from either side.
    pub(super) fn on(&self, (x, y): (f64, f64), z: f64, normal: Rgb, clear: bool) -> Rgb {
        let p = self.mm([x, y, z]);
        let n = normal.map(f64::from);
        let mut sum = [0.0_f32; 3];
        for l in &self.lamps {
            let along = sub(l.ends[1], l.ends[0]);
            let long = super::dot(along, along);
            let t = match long > 0.0 {
                true => (super::dot(sub(p, l.ends[0]), along) / long).clamp(0.0, 1.0),
                false => 0.0,
            };
            let v = sub(p, [0, 1, 2].map(|k| l.ends[0][k] + t * along[k]));
            let far = super::dot(v, v).sqrt();
            if far < 1e-6 {
                continue;
            }
            let sent = match l.way {
                Some(w) => super::dot(v, w) / far,
                None => 0.25,
            };
            let got = match -super::dot(v, n) / far {
                c if clear => c.abs(),
                c => c,
            };
            if sent <= 0.0 || got <= 0.0 {
                continue;
            }
            // As from a line up close, and as from a point far off.
            let spread = far * (far * far + 0.25 * long).sqrt() + 4.0;
            let light = SPILL * (l.power * sent * got / (std::f64::consts::PI * spread)) as f32;
            for (s, c) in sum.iter_mut().zip(l.color) {
                *s += light * c;
            }
        }
        // Up close the lamp would drown the surface's own colour.
        sum.map(|s| 1.6 * s / (1.6 + s))
    }
}

/// Whether two groups shine to the same side.
fn alike(a: &Group, b: &Group) -> bool {
    let round = |g: &Group| size(g.normal) < 0.5 * g.area;
    match (round(a), round(b)) {
        (true, true) => true,
        (false, false) => super::dot(a.normal, b.normal) > ALIKE * size(a.normal) * size(b.normal),
        _ => false,
    }
}

impl Group {
    fn join(&mut self, o: Group) {
        self.area += o.area;
        self.power += o.power;
        for k in 0..3 {
            self.normal[k] += o.normal[k];
            self.color[k] += o.color[k];
        }
        self.points.extend(o.points);
    }

    fn lamp(self) -> Option<Lamp> {
        if self.power <= 0.0 {
            return None;
        }
        let count = self.points.len() as f64;
        let middle = [0, 1, 2].map(|k| self.points.iter().map(|p| p[k]).sum::<f64>() / count);
        let farthest = |from: [f64; 3]| {
            let far = |p: &[f64; 3]| size(sub(*p, from));
            let of = self.points.iter().max_by(|a, b| far(a).total_cmp(&far(b)));
            of.copied().unwrap_or(from)
        };
        let a = farthest(middle);
        let b = farthest(a);
        let long = size(sub(b, a));
        // Half as far in from either end as it is wide, and through the middle.
        let wide = match long > 0.0 {
            true => (self.area / long).min(long),
            false => 0.0,
        };
        let reach = 0.5 * (long - wide).max(0.0) / long.max(1e-9);
        let way = sub(b, a).map(|v| v * reach);
        let total: f64 = self.power;
        Some(Lamp {
            ends: [-1.0, 1.0].map(|s| [0, 1, 2].map(|k| middle[k] + s * way[k])),
            way: (size(self.normal) >= 0.5 * self.area)
                .then(|| self.normal.map(|n| n / size(self.normal))),
            // The strength is in the power.
            color: self.color.map(|c| (c / total) as f32),
            power: total,
        })
    }
}

/// Bright light keeps its colour: what is over the brightest a picture can
/// show runs to white slowly, and not channel by channel.
pub(super) fn tone(c: Rgb) -> Rgb {
    let top = c[0].max(c[1]).max(c[2]);
    if top <= 1.0 {
        return c;
    }
    let white = 0.75 * (1.0 - 1.0 / top);
    c.map(|v| v / top * (1.0 - white) + white)
}

/// Lays the glow of what shines over the picture. `cells` has the light given
/// off in each cell, `wide` to a row.
pub(super) fn glow(rgba: &mut [u8], (w, h): (usize, usize), cells: &[Rgb]) {
    let wide = w.div_ceil(CELL);
    let tall = h.div_ceil(CELL);
    let mut sum = vec![[0.0_f32; 3]; cells.len()];
    for (reach, strength) in GLOW {
        let r = ((reach * h as f64 / CELL as f64).round() as usize).max(1);
        let mut soft = cells.to_vec();
        for _ in 0..3 {
            soft = blurred(&soft, (wide, tall), r, true);
            soft = blurred(&soft, (wide, tall), r, false);
        }
        for (s, v) in sum.iter_mut().zip(soft) {
            for k in 0..3 {
                s[k] += strength * v[k];
            }
        }
    }
    for y in 0..h {
        let (r0, r1, fy) = between(y, tall);
        for x in 0..w {
            let (c0, c1, fx) = between(x, wide);
            let px = &mut rgba[(y * w + x) * 4..][..3];
            for (k, px) in px.iter_mut().enumerate() {
                let row =
                    |r: usize| sum[r * wide + c0][k] * (1.0 - fx) + sum[r * wide + c1][k] * fx;
                let light = row(r0) * (1.0 - fy) + row(r1) * fy;
                if light > 1e-5 {
                    let own = super::from_srgb(*px);
                    // Laid over as light on a film: it never clips.
                    *px = super::to_srgb(1.0 - (1.0 - own) * (-light).exp());
                }
            }
        }
    }
}

/// The two cells whose middles pixel `at` lies between, and how far along.
fn between(at: usize, cells: usize) -> (usize, usize, f32) {
    let t = ((at as f32 + 0.5) / CELL as f32 - 0.5).clamp(0.0, (cells - 1) as f32);
    let i = t.floor() as usize;
    (i, (i + 1).min(cells - 1), t - i as f32)
}

/// Each cell as the mean of those within `r` of it, along a row or a column.
fn blurred(of: &[Rgb], (wide, tall): (usize, usize), r: usize, rows: bool) -> Vec<Rgb> {
    let (lines, long) = if rows { (tall, wide) } else { (wide, tall) };
    let at = |line: usize, i: usize| match rows {
        true => line * wide + i,
        false => i * wide + line,
    };
    let mut out = vec![[0.0_f32; 3]; of.len()];
    let share = 1.0 / (2 * r + 1) as f64;
    for line in 0..lines {
        let mut sum = [0.0_f64; 3];
        let add = |sum: &mut [f64; 3], i: usize, sign: f64| {
            for (s, v) in sum.iter_mut().zip(of[at(line, i)]) {
                *s += sign * f64::from(v);
            }
        };
        for i in 0..r.min(long) {
            add(&mut sum, i, 1.0);
        }
        for i in 0..long {
            if i + r < long {
                add(&mut sum, i + r, 1.0);
            }
            if i > r {
                add(&mut sum, i - r - 1, -1.0);
            }
            out[at(line, i)] = sum.map(|s| (s.max(0.0) * share) as f32);
        }
    }
    out
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|k| a[k] - b[k])
}

fn size(v: [f64; 3]) -> f64 {
    super::dot(v, v).sqrt()
}
