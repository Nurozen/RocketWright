//! Draws a [`SceneRequest`] (C9): the pictures an agent asks for of custom
//! parts and of a rocket that has them.
//!
//! `rocketwright-render` draws the studio pictures and needs an app, a window
//! server and a GPU for it. An agent at a command line, on a build machine or
//! beside a person at work has none of those to spare, so these are worked out
//! here, on the processor: triangles into a depth buffer, nothing between the
//! request and the pixels but arithmetic. The same request gives the same
//! bytes on the same machine.
//!
//! Three things are done for whoever reads the picture:
//! - the edges of the shape are drawn, and the outline of one thing before
//!   another, so that a white part on white paper has a form;
//! - what a section opens is filled and hatched. A pixel of the plane is in
//!   the material when the line of sight from there leaves the solid once more
//!   than it enters it; no solid is cut for it, so a mesh that would not go
//!   through a boolean is still filled;
//! - what is clear is sorted at every pixel, so a tube in a tube is right from
//!   every side.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use rw_api::{PictureLook, SceneItem, ScenePaper, ScenePlane, SceneRequest, SceneStyle};
use rw_model::components::appearance::Pbr;
use rw_part::mesh::MeshFile;

use crate::render2d::Raster;

mod night;

use night::Night;

/// Samples to a pixel, along each side.
const FINE: usize = 3;
/// Rows of pixels worked on at once. Bounds the memory of a large picture.
const BAND: u32 = 64;
/// Sample rows a band knows of its neighbours, for outlines.
const MARGIN: usize = 2;
/// Steps of a vertex between two samples, so that triangles with a common
/// edge share it to the last bit.
const GRID: f64 = 256.0;
/// Beyond so many samples from the picture the arithmetic is no longer exact.
const FAR: f64 = 1e12;
/// How far the plane is moved to the side that goes, mm: a face in the plane
/// is then a face and no speckle.
const OFF: f64 = 1e-3;

/// Linear light.
type Rgb = [f32; 3];

const PAPER: Rgb = [0.905, 0.925, 0.945];

// The colours of a drawing on the dark ground, linear. They are the app's:
// its viewport's ground, the grey and the hatching of its cut rocket and its
// text (`tokens.css`, `section.ts`).
/// `--rw-bg-viewport-bottom`, #171c20.
const GROUND: Rgb = [0.0086, 0.0116, 0.0144];
/// #aab3b8 and #4e565b.
const CUT: [Rgb; 2] = [[0.402, 0.451, 0.479], [0.0762, 0.0931, 0.1046]];
/// `--rw-text-primary`, #e6e9ea.
const LINE: Rgb = [0.791, 0.815, 0.823];
/// How much is left of what lies behind the cut.
const FAINT: f32 = 0.16;
const STAND_IN: Rgb = [0.90, 0.36, 0.02];

/// A mesh as this picture sees it: x to the right and y down, in samples, z
/// toward the eye, in mm.
struct Seen<'a> {
    mesh: &'a MeshFile,
    points: Vec<[f64; 3]>,
    /// To the right, up and toward the eye.
    normals: Vec<[f32; 3]>,
    /// The look of each face of the mesh, in `looks`.
    faces: Vec<u16>,
    looks: Vec<Paint>,
    /// The edges of the shape.
    lines: Vec<Vec<[f64; 3]>>,
    /// Where the plane cuts what is marked, its colour, and half the width of
    /// the line in samples. On the dark ground all that is cut has such a line.
    marks: Vec<([[f64; 3]; 2], Rgb, i64)>,
    /// Outline of the points: x and y.
    span: [(f64, f64); 2],
}

/// A look, ready for the shader.
#[derive(Debug, Clone, Copy)]
struct Paint {
    base: Rgb,
    glow: Rgb,
    metal: f32,
    /// Exponent of the highlight, and how strong it is.
    gloss: (f32, f32),
    /// How much of what is behind it is hidden, looked at squarely.
    cover: f32,
    style: SceneStyle,
    marked: bool,
}

/// The plane as this picture sees it: `z` of a sample on it, and whether the
/// eye is on the side that is taken away.
struct Cut {
    z: Box<dyn Fn(f64, f64) -> f64 + Sync>,
    faces_eye: bool,
    /// The plane is seen from its edge: what goes is on one side of the
    /// picture. For a sample, whether it stays.
    edge_on: Option<Box<dyn Fn(f64, f64) -> bool + Sync>>,
}

/// Something at a sample that lets light through.
#[derive(Clone, Copy)]
struct Layer {
    at: u32,
    z: f32,
    color: Rgb,
    cover: f32,
}

/// Draws the request. `meshes` holds at least those it names.
pub fn draw(req: &SceneRequest, meshes: &BTreeMap<String, MeshFile>) -> Result<Raster, String> {
    let (w, h) = (req.width, req.height);
    let samples = (w as usize * FINE, h as usize * FINE);
    let cam = &req.camera;
    let right = cross(cam.up, cam.from);
    let axes = [right, cam.up, cam.from];
    let scale = samples.1 as f64 / cam.height;
    let half = [samples.0 as f64 / 2.0, samples.1 as f64 / 2.0];
    let project = |p: [f64; 3]| {
        let d = [0, 1, 2].map(|k| p[k] - cam.center[k]);
        [
            half[0] + dot(d, axes[0]) * scale,
            half[1] - dot(d, axes[1]) * scale,
            dot(d, axes[2]),
        ]
    };

    let dark = req.paper == ScenePaper::Dark;
    let mut seen = Vec::with_capacity(req.items.len());
    for item in &req.items {
        let mesh = (meshes.get(&item.mesh))
            .ok_or_else(|| format!("the mesh of `{}` is not at hand", item.name))?;
        let points: Vec<[f64; 3]> = (mesh.positions.iter())
            .map(|p| project(item.pose.apply(p.map(f64::from))))
            .collect();
        let normals = (mesh.normals.iter())
            .map(|n| {
                let n = item.pose.direction(n.map(f64::from));
                axes.map(|a| dot(n, a) as f32)
            })
            .collect();
        let lines = (mesh.edges.iter())
            .map(|e| {
                let p = e.points.iter().map(|p| p.map(f64::from));
                p.map(|p| project(item.pose.apply(p))).collect()
            })
            .collect();
        let mut looks = vec![paint(&item.look, item.style)];
        let faces = (mesh.faces.iter())
            .map(|f| match item.faces.get(&f.name) {
                Some(l) if !f.name.is_empty() => {
                    looks.push(Paint {
                        marked: item.marked.contains(&f.name),
                        ..paint(l, item.style)
                    });
                    (looks.len() - 1) as u16
                }
                _ => 0,
            })
            .collect();
        let mut marks = Vec::new();
        if let Some(plane) = &req.section {
            let mut lines = |marked: bool, color: &dyn Fn(&Pbr) -> Rgb, wide: i64| {
                let cut = cut_lines(item, mesh, plane, marked).into_iter();
                marks.extend(cut.map(|(ends, look)| (ends.map(&project), color(look), wide)));
            };
            if dark {
                lines(false, &|_| LINE, OUTLINE);
            }
            lines(
                true,
                &|look| paint(look, item.style).base,
                MARK[usize::from(dark)],
            );
        }
        let span = [0, 1].map(|k| {
            points
                .iter()
                .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
                    (lo.min(p[k]), hi.max(p[k]))
                })
        });
        seen.push(Seen {
            mesh,
            points,
            normals,
            faces,
            looks,
            lines,
            marks,
            span,
        });
    }

    let cut = req.section.as_ref().map(|s| {
        let n = axes.map(|a| dot(s.normal, a));
        let at = s.at + OFF - dot(s.normal, cam.center);
        // n0 r + n1 u + n2 z = at, for r and u in mm.
        let place =
            move |x: f64, y: f64| at - n[0] * (x - half[0]) / scale + n[1] * (y - half[1]) / scale;
        if n[2].abs() < 1e-6 {
            Cut {
                z: Box::new(|_, _| f64::INFINITY),
                faces_eye: false,
                edge_on: Some(Box::new(move |x, y| place(x, y) >= 0.0)),
            }
        } else {
            Cut {
                z: Box::new(move |x, y| place(x, y) / n[2]),
                faces_eye: n[2] > 0.0,
                edge_on: None,
            }
        }
    });

    let night = (req.look == PictureLook::Night).then(|| Night::of(&seen, half, scale));
    let wide = (w as usize).div_ceil(night::CELL);
    let cells = night
        .as_ref()
        .map_or(0, |_| wide * (h as usize).div_ceil(night::CELL));
    let mut shine = vec![[0.0_f32; 3]; cells];

    let bands = h.div_ceil(BAND);
    let next = AtomicU32::new(0);
    let mut rgba = vec![0_u8; w as usize * h as usize * 4];
    let done = Mutex::new((&mut rgba, &mut shine));
    let hands = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(8);
    std::thread::scope(|s| {
        for _ in 0..hands {
            s.spawn(|| {
                loop {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    if n >= bands {
                        return;
                    }
                    let rows = n * BAND..((n + 1) * BAND).min(h);
                    let first = rows.start as usize * w as usize * 4;
                    let band = Band::new(samples, &rows, night.as_ref(), dark);
                    let (px, glow) = band.drawn(&seen, cut.as_ref(), scale);
                    let mut all = done.lock().unwrap_or_else(|e| e.into_inner());
                    all.0[first..first + px.len()].copy_from_slice(&px);
                    // A band is a whole number of cells high.
                    let first = rows.start as usize / night::CELL * wide;
                    if !glow.is_empty() {
                        all.1[first..first + glow.len()].copy_from_slice(&glow);
                    }
                }
            });
        }
    });
    if night.is_some() {
        night::glow(&mut rgba, (w as usize, h as usize), &shine);
    }
    Ok(Raster {
        width: w,
        height: h,
        rgba,
    })
}

/// Some rows of the picture, in samples.
struct Band<'n> {
    wide: usize,
    /// The first sample row held, which may be above the picture.
    top: i64,
    rows: usize,
    depth: Vec<f32>,
    color: Vec<Rgb>,
    /// The item seen at a sample, from 1.
    who: Vec<u32>,
    layers: Vec<Layer>,
    night: Option<&'n Night>,
    /// Drawn on the dark ground ([`ScenePaper::Dark`]).
    dark: bool,
    /// At night, the light given off at a sample.
    glow: Vec<Rgb>,
}

impl<'n> Band<'n> {
    fn new(
        (wide, _): (usize, usize),
        rows: &std::ops::Range<u32>,
        night: Option<&'n Night>,
        dark: bool,
    ) -> Band<'n> {
        let ground = match night {
            Some(_) => night::DARK,
            None if dark => GROUND,
            None => PAPER,
        };
        let top = rows.start as i64 * FINE as i64 - MARGIN as i64;
        let rows = (rows.end - rows.start) as usize * FINE + 2 * MARGIN;
        let n = wide * rows;
        Band {
            wide,
            top,
            rows,
            depth: vec![f32::NEG_INFINITY; n],
            color: vec![ground; n],
            who: vec![0; n],
            layers: Vec::new(),
            night,
            dark,
            glow: vec![[0.0; 3]; night.map_or(0, |_| n)],
        }
    }

    fn drawn(mut self, seen: &[Seen<'_>], cut: Option<&Cut>, scale: f64) -> (Vec<u8>, Vec<Rgb>) {
        let here = |s: &&(usize, &Seen<'_>)| {
            let (lo, hi) = s.1.span[1];
            lo.is_finite()
                && hi >= self.top as f64 - 2.0
                && lo <= (self.top + self.rows as i64) as f64 + 2.0
        };
        let all: Vec<(usize, &Seen<'_>)> = seen.iter().enumerate().collect();
        let near: Vec<(usize, &Seen<'_>)> = all.iter().filter(here).copied().collect();
        let mut inside = vec![0_i16; if cut.is_some() { self.depth.len() } else { 0 }];
        for (n, s) in &near {
            self.faces(*n, s, cut, &mut inside);
        }
        self.outlines();
        let mut line = vec![f32::NEG_INFINITY; self.depth.len()];
        for (_, s) in &near {
            self.edges(s, cut, scale, &mut line);
            self.marks(s, scale);
        }
        self.blend();
        (self.shrunk(), self.shine())
    }

    fn faces(&mut self, n: usize, s: &Seen<'_>, cut: Option<&Cut>, inside: &mut [i16]) {
        let fills = cut.is_some_and(|c| c.faces_eye);
        let mut face = 0;
        for (t, tri) in s.mesh.triangles.iter().enumerate() {
            while (s.mesh.faces.get(face)).is_some_and(|f| f.triangles.end as usize <= t) {
                face += 1;
            }
            let look = &s.looks[s.faces.get(face).copied().unwrap_or(0) as usize];
            let [a, b, c] = tri.map(|i| i as usize);
            self.triangle(
                [s.points[a], s.points[b], s.points[c]],
                |band, at, (x, y), k, back| {
                    let z = (0..3)
                        .map(|i| k[i] * s.points[tri[i] as usize][2])
                        .sum::<f64>();
                    if let Some(c) = cut {
                        if c.edge_on.as_ref().is_some_and(|stays| !stays(x, y)) {
                            return;
                        }
                        let plane = (c.z)(x, y);
                        let gone = if c.faces_eye { z > plane } else { z < plane };
                        if gone && c.edge_on.is_none() {
                            return;
                        }
                        if fills {
                            inside[at] += if back { 1 } else { -1 };
                        }
                    }
                    let normal = [0, 1, 2].map(|j| {
                        (0..3)
                            .map(|i| k[i] as f32 * s.normals[tri[i] as usize][j])
                            .sum::<f32>()
                    });
                    band.put(n, at, z as f32, look, normal, (x, y));
                },
            );
        }
        if !fills {
            return;
        }
        let Some(c) = cut else { return };
        let paint = Paint {
            glow: [0.0; 3],
            ..s.looks[0]
        };
        let (lo, hi) = s.span[0];
        let from = lo.floor().max(0.0) as usize;
        let to = (hi.ceil().max(0.0) as usize + 1).min(self.wide);
        for row in 0..self.rows {
            for col in from..to {
                let at = row * self.wide + col;
                if std::mem::take(&mut inside[at]) <= 0 {
                    continue;
                }
                let (x, y) = self.middle(at);
                self.fill(n, at, (c.z)(x, y) as f32, &paint, (x, y));
            }
        }
    }

    /// The middle of a sample, in the picture.
    fn middle(&self, at: usize) -> (f64, f64) {
        let row = (at / self.wide) as i64 + self.top;
        ((at % self.wide) as f64 + 0.5, row as f64 + 0.5)
    }

    /// Calls `each` with every sample whose middle is in the triangle, the
    /// weights of its corners there, and whether it is seen from behind. A
    /// sample on an edge two triangles share is in one of them.
    fn triangle(
        &mut self,
        p: [[f64; 3]; 3],
        mut each: impl FnMut(&mut Band, usize, (f64, f64), [f64; 3], bool),
    ) {
        let grid = |v: f64| (v * GRID).round();
        if p.iter().any(|v| !(v[0].abs() < FAR && v[1].abs() < FAR)) {
            return;
        }
        let mut q = p.map(|v| [grid(v[0]) as i64, grid(v[1]) as i64]);
        let area = |a: [i64; 2], b: [i64; 2], c: [i64; 2]| {
            i128::from(b[0] - a[0]) * i128::from(c[1] - a[1])
                - i128::from(b[1] - a[1]) * i128::from(c[0] - a[0])
        };
        let whole = area(q[0], q[1], q[2]);
        if whole == 0 {
            return;
        }
        // y goes down, so a face turned to the eye goes clockwise here.
        let back = whole > 0;
        let order = if back { [0, 1, 2] } else { [0, 2, 1] };
        q = order.map(|i| q[i]);
        let whole = whole.unsigned_abs() as f64;
        let g = GRID as i64;
        let range = |k: usize, lo: i64, hi: i64| {
            let a = q.iter().map(|v| v[k]).min().unwrap_or(0);
            let b = q.iter().map(|v| v[k]).max().unwrap_or(0);
            // Middles are at n + 1/2.
            let first = (a - g / 2).div_euclid(g).max(lo);
            let last = ((b - g / 2).div_euclid(g) + 1).min(hi);
            first..last + 1
        };
        let cols = range(0, 0, self.wide as i64 - 1);
        let rows = range(1, self.top, self.top + self.rows as i64 - 1);
        // The weight of a corner is the area the opposite edge spans.
        let edges = [(1, 2), (2, 0), (0, 1)].map(|(a, b)| {
            let (a, b) = (q[a], q[b]);
            let (dx, dy) = (i128::from(b[0] - a[0]), i128::from(b[1] - a[1]));
            (a, dx, dy, dy > 0 || (dy == 0 && dx > 0))
        });
        for row in rows {
            let y = row * g + g / 2;
            let x = cols.start * g + g / 2;
            let mut e =
                edges.map(|(a, dx, dy, _)| dx * i128::from(y - a[1]) - dy * i128::from(x - a[0]));
            // The columns inside all three edges, counted from the first: a
            // long thin triangle has few of those its box has.
            let (mut from, mut to) = (0, i128::from(cols.end - cols.start));
            for i in 0..3 {
                let over = e[i] - i128::from(!edges[i].3);
                match edges[i].2 * i128::from(g) {
                    0 if over < 0 => to = 0,
                    0 => {}
                    step if step > 0 => to = to.min(over.div_euclid(step) + 1),
                    step => from = from.max(-over.div_euclid(-step)),
                }
            }
            for i in 0..3 {
                e[i] -= edges[i].2 * i128::from(g) * from;
            }
            for n in from..to {
                let mut k = [0.0; 3];
                for i in 0..3 {
                    k[order[i]] = e[i] as f64 / whole;
                    e[i] -= edges[i].2 * i128::from(g);
                }
                let col = cols.start + n as i64;
                let at = (row - self.top) as usize * self.wide + col as usize;
                each(self, at, (col as f64 + 0.5, row as f64 + 0.5), k, back);
            }
        }
    }

    fn put(&mut self, n: usize, at: usize, z: f32, look: &Paint, normal: Rgb, xy: (f64, f64)) {
        let clear = look.cover < 1.0;
        if z <= self.depth[at] - if clear { TOUCH } else { 0.0 } {
            return;
        }
        let (mut color, facing) = self.lit(look, normal, xy, z, clear);
        if look.style == SceneStyle::StandIn {
            if stripe(xy, 9.0, false) {
                color = STAND_IN.map(|c| c * self.drawn_at());
            }
            self.layer(at, z, color, 0.55);
        } else if clear {
            // Glass hides more the flatter one looks along it.
            let rim = (1.0 - facing).powi(3);
            self.layer(at, z, color, look.cover + (1.0 - look.cover) * 0.75 * rim);
        } else {
            self.depth[at] = z;
            self.color[at] = color;
            self.who[at] = n as u32 + 1;
            if self.night.is_some() {
                self.glow[at] = look.glow;
            }
        }
    }

    /// The light off a surface in this picture, and how squarely it is seen.
    fn lit(&self, p: &Paint, n: Rgb, xy: (f64, f64), z: f32, clear: bool) -> (Rgb, f32) {
        let (color, facing, n) = lit(p, n);
        let Some(night) = self.night else {
            let faint = self.dark && !p.marked;
            let color = if faint {
                mix(GROUND, color, FAINT)
            } else {
                color
            };
            return (color, facing);
        };
        let lamps = night.on(xy, f64::from(z), n, clear);
        // What is clear lets the light through and has little of it to show.
        let body = (1.0 - 0.5 * p.metal) * if clear { 0.35 } else { 1.0 };
        let color = [0, 1, 2].map(|k| {
            let studio = color[k] - p.glow[k];
            studio * night::AMBIENT + p.base[k] * body * lamps[k] + p.glow[k]
        });
        (night::tone(color), facing)
    }

    /// How bright what is no surface is drawn: hatching and marks.
    fn drawn_at(&self) -> f32 {
        self.night.map_or(1.0, |_| night::DRAWN)
    }

    /// A line over `c`: dark on what is light, and light on what is dark.
    fn inked(&self, c: Rgb) -> Rgb {
        let bright = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        match self.night {
            None if self.dark => mix(c, LINE, 0.2),
            _ if bright > 0.06 => c.map(|v| v * 0.22),
            None => c.map(|v| v + 0.16),
            Some(_) => c.map(|v| v + 0.02),
        }
    }

    /// At night, the light given off in each cell of the glow.
    fn shine(&self) -> Vec<Rgb> {
        if self.night.is_none() {
            return Vec::new();
        }
        let side = FINE * night::CELL;
        let rows = self.rows - 2 * MARGIN;
        let wide = self.wide.div_ceil(side);
        let mut out = vec![[0.0_f32; 3]; wide * rows.div_ceil(side)];
        for row in 0..rows {
            for col in 0..self.wide {
                let glow = self.glow[(row + MARGIN) * self.wide + col];
                let cell = &mut out[row / side * wide + col / side];
                for k in 0..3 {
                    cell[k] += glow[k] / (side * side) as f32;
                }
            }
        }
        out
    }

    /// Material the plane goes through.
    fn fill(&mut self, n: usize, at: usize, z: f32, look: &Paint, xy: (f64, f64)) {
        if z <= self.depth[at] {
            return;
        }
        let other = n % 2 == 1;
        let color = if self.dark {
            CUT[usize::from(hatch(xy, other))]
        } else {
            let dark = stripe(xy, 7.0, other);
            look.base.map(|c| {
                let c = 0.12 + 0.80 * c;
                if dark { c * 0.55 } else { c }
            })
        };
        let color = color.map(|c| c * self.drawn_at());
        self.depth[at] = z;
        self.color[at] = color;
        self.who[at] = n as u32 + 1;
        if self.night.is_some() {
            self.glow[at] = [0.0; 3];
        }
    }

    fn layer(&mut self, at: usize, z: f32, color: Rgb, cover: f32) {
        self.layers.push(Layer {
            at: at as u32,
            z,
            color,
            cover,
        });
    }

    /// Darkens the near side of where one thing ends before another.
    fn outlines(&mut self) {
        let mut dark = Vec::new();
        for row in MARGIN..self.rows - MARGIN {
            for col in 0..self.wide {
                let at = row * self.wide + col;
                let me = self.who[at];
                if me == 0 {
                    continue;
                }
                let mut near = [None; 4];
                near[0] = (col >= 1).then(|| at - 1);
                near[1] = (col + 1 < self.wide).then_some(at + 1);
                near[2] = Some(at - self.wide);
                near[3] = Some(at + self.wide);
                let ends = |o: usize| self.who[o] != me && self.depth[o] < self.depth[at];
                if near.into_iter().flatten().any(ends) {
                    dark.push(at);
                }
            }
        }
        for at in dark {
            self.color[at] = self.inked(self.color[at]);
        }
    }

    /// Calls `each` with the points of the line from `a` to `b`, one to a sample,
    /// that are on the band or less than `around` samples from it. They are the
    /// same ones for every band, so a line goes through all of them without a
    /// break; what is far outside, which at a close look is nearly all of a line,
    /// costs nothing.
    fn along(
        &mut self,
        a: [f64; 3],
        b: [f64; 3],
        around: i64,
        mut each: impl FnMut(&mut Band, [f64; 3]),
    ) {
        let long = (b[0] - a[0]).abs().max((b[1] - a[1]).abs());
        if long.is_nan() || long >= FAR {
            return;
        }
        let steps = long.ceil().max(1.0);
        let around = around as f64 + 1.0;
        let top = self.top as f64;
        let held = [(0.0, self.wide as f64), (top, top + self.rows as f64)];
        let (mut from, mut to) = (0.0_f64, 1.0_f64);
        for (k, (lo, hi)) in held.into_iter().enumerate() {
            let (lo, hi, d) = (lo - around - a[k], hi + around - a[k], b[k] - a[k]);
            if d == 0.0 {
                if lo > 0.0 || hi < 0.0 {
                    return;
                }
                continue;
            }
            let (t, u) = (lo / d, hi / d);
            (from, to) = (from.max(t.min(u)), to.min(t.max(u)));
        }
        if from > to {
            return;
        }
        // One more at each end, for what the divisions round away.
        let first = (from * steps).floor() as i64 - 1;
        let last = (to * steps).ceil() as i64 + 1;
        for i in first.max(0)..=last.min(steps as i64) {
            let t = i as f64 / steps;
            each(self, [0, 1, 2].map(|k| a[k] + t * (b[k] - a[k])));
        }
    }

    /// Draws the edges of the shape that nothing hides.
    fn edges(&mut self, s: &Seen<'_>, cut: Option<&Cut>, scale: f64, line: &mut [f32]) {
        let clear = s.looks[0].cover < 1.0 || s.looks[0].style == SceneStyle::StandIn;
        // Half a sample of a face at 80 degrees to the picture.
        let lift = 3.0 / scale;
        let mut hit: Vec<usize> = Vec::new();
        for points in &s.lines {
            for ends in points.windows(2) {
                self.along(ends[0], ends[1], 1, |band, p| {
                    if let Some(c) = cut {
                        let gone = match &c.edge_on {
                            Some(stays) => !stays(p[0], p[1]),
                            None => {
                                let plane = (c.z)(p[0], p[1]);
                                if c.faces_eye {
                                    p[2] > plane + OFF
                                } else {
                                    p[2] < plane - OFF
                                }
                            }
                        };
                        if gone {
                            return;
                        }
                    }
                    let (col, row) = (p[0].floor() as i64, p[1].floor() as i64 - band.top);
                    let z = (p[2] + lift) as f32;
                    for (dx, dy) in [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)] {
                        let (c, r) = (col + dx, row + dy);
                        if c < 0 || r < 0 || c >= band.wide as i64 || r >= band.rows as i64 {
                            continue;
                        }
                        let at = r as usize * band.wide + c as usize;
                        if z <= band.depth[at] || z <= line[at] {
                            continue;
                        }
                        if line[at] == f32::NEG_INFINITY {
                            hit.push(at);
                        }
                        line[at] = z;
                    }
                });
            }
        }
        for at in hit {
            let z = std::mem::replace(&mut line[at], f32::NEG_INFINITY);
            if clear {
                let ink = [0.05, 0.07, 0.09].map(|c| c * self.drawn_at());
                self.layer(at, z, ink, 0.45);
            } else {
                self.color[at] = self.inked(self.color[at]);
            }
        }
    }

    /// Draws the lines the plane cuts what is marked in, over the edges.
    fn marks(&mut self, s: &Seen<'_>, scale: f64) {
        let near = 1.0 / scale;
        for ([a, b], color, wide) in &s.marks {
            let wide = *wide;
            self.along(*a, *b, wide, |band, p| {
                let (col, row) = (p[0].floor() as i64, p[1].floor() as i64 - band.top);
                for dy in -wide..=wide {
                    for dx in -wide..=wide {
                        let (c, r) = (col + dx, row + dy);
                        let round = dx * dx + dy * dy <= wide * wide;
                        if !round
                            || c < 0
                            || r < 0
                            || c >= band.wide as i64
                            || r >= band.rows as i64
                        {
                            continue;
                        }
                        let at = r as usize * band.wide + c as usize;
                        if (p[2] + near) as f32 >= band.depth[at] {
                            band.color[at] = *color;
                        }
                    }
                }
            });
        }
    }

    /// Lays what is clear over what is behind it.
    fn blend(&mut self) {
        let mut layers = std::mem::take(&mut self.layers);
        layers.retain(|l| l.z > self.depth[l.at as usize] - TOUCH);
        layers.sort_by(|a, b| a.at.cmp(&b.at).then(a.z.total_cmp(&b.z)));
        for l in layers {
            let c = &mut self.color[l.at as usize];
            *c = [0, 1, 2].map(|k| c[k] * (1.0 - l.cover) + l.color[k] * l.cover);
        }
    }

    /// The pixels, as sRGB.
    fn shrunk(&self) -> Vec<u8> {
        let wide = self.wide / FINE;
        let rows = (self.rows - 2 * MARGIN) / FINE;
        let mut out = Vec::with_capacity(wide * rows * 4);
        for y in 0..rows {
            for x in 0..wide {
                let mut sum = [0.0_f32; 3];
                for dy in 0..FINE {
                    let row = MARGIN + y * FINE + dy;
                    for dx in 0..FINE {
                        let c = self.color[row * self.wide + x * FINE + dx];
                        for k in 0..3 {
                            sum[k] += c[k].min(1.0);
                        }
                    }
                }
                out.extend(sum.map(|v| to_srgb(v / (FINE * FINE) as f32)));
                out.push(255);
            }
        }
        out
    }
}

/// The lines the plane of the section cuts the faces in that are marked, or the
/// others, and how each face looks.
fn cut_lines<'i>(
    item: &'i SceneItem,
    mesh: &MeshFile,
    plane: &ScenePlane,
    marked: bool,
) -> Vec<([[f64; 3]; 2], &'i Pbr)> {
    let mut out = Vec::new();
    for f in &mesh.faces {
        let look = match item.faces.get(&f.name) {
            Some(look) if item.marked.contains(&f.name) == marked => look,
            None if !marked => &item.look,
            _ => continue,
        };
        for t in &mesh.triangles[f.triangles.start as usize..f.triangles.end as usize] {
            let p = t.map(|i| item.pose.apply(mesh.positions[i as usize].map(f64::from)));
            let off = p.map(|p| dot(plane.normal, p) - plane.at);
            let mut ends = ([(0, 1), (1, 2), (2, 0)].into_iter())
                .filter(|(a, b)| (off[*a] < 0.0) != (off[*b] < 0.0))
                .map(|(a, b)| {
                    let t = off[a] / (off[a] - off[b]);
                    [0, 1, 2].map(|k| p[a][k] + t * (p[b][k] - p[a][k]))
                });
            if let (Some(a), Some(b)) = (ends.next(), ends.next()) {
                out.push(([a, b], look));
            }
        }
    }
    out
}

/// Half the width of the line round what is marked, in samples: on white, and
/// on the dark ground, where a picture is shown at half its size.
const MARK: [i64; 2] = [3, 6];
/// And of the one round all else that is cut, on the dark ground.
const OUTLINE: i64 = 1;

/// How far behind what is solid, in samples, a clear surface still counts as
/// before it: a glass tube on the coupler that fills it.
const TOUCH: f32 = 0.2;

/// Every so many samples a stripe, one way or the other.
fn stripe((x, y): (f64, f64), wide: f64, other: bool) -> bool {
    let along = if other { x - y } else { x + y };
    (along / (wide * FINE as f64 / 3.0)).rem_euclid(3.0) < 1.0
}

/// The hatching of a drawing: thin lines, far enough apart for a picture shown
/// at half its size.
fn hatch((x, y): (f64, f64), other: bool) -> bool {
    let along = if other { x - y } else { x + y };
    (along / FINE as f64).rem_euclid(13.0) < 2.5
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [0, 1, 2].map(|k| a[k] + t * (b[k] - a[k]))
}

fn paint(l: &Pbr, style: SceneStyle) -> Paint {
    let linear = |c: [u8; 3]| c.map(from_srgb);
    let tint = linear(l.tint);
    let through = match style {
        SceneStyle::Clear => 0.9_f32.max(l.transmission as f32),
        _ => l.transmission as f32,
    };
    let base = linear(l.color);
    let rough = l.roughness as f32;
    Paint {
        base: [0, 1, 2].map(|k| base[k] * tint[k]),
        glow: linear(l.emission).map(|c| c * l.emission_strength as f32),
        metal: l.metalness as f32,
        gloss: (
            2.0 + 90.0 * (1.0 - rough).powi(3),
            0.30 * (1.0 - rough).powi(2),
        ),
        cover: if through < 0.02 {
            1.0
        } else {
            1.0 - 0.85 * through
        },
        style,
        marked: false,
    }
}

/// The light off a surface in the studio, how squarely it is looked at, and
/// its unit normal on the eye's side. Two lamps by the eye's left and right
/// shoulder and a bright sky.
fn lit(p: &Paint, n: Rgb) -> (Rgb, f32, Rgb) {
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    let mut n = if len > 1e-6 {
        n.map(|v| v / len)
    } else {
        [0.0, 0.0, 1.0]
    };
    if n[2] < 0.0 {
        n = n.map(|v| -v);
    }
    let lamp = |l: Rgb| (n[0] * l[0] + n[1] * l[1] + n[2] * l[2]).max(0.0);
    let sky = 0.5 + 0.5 * n[1];
    let light =
        0.20 + 0.20 * sky + 0.52 * lamp([-0.42, 0.62, 0.66]) + 0.20 * lamp([0.75, 0.10, 0.65]);
    let shine = p.gloss.1 * lamp([-0.231, 0.341, 0.911]).powf(p.gloss.0);
    let body = 1.0 - 0.25 * p.metal;
    let color = [0, 1, 2].map(|k| {
        let own = p.base[k] * light * body;
        let high = shine * (1.0 + p.metal * (2.0 * p.base[k] - 1.0));
        own + high + p.glow[k]
    });
    (color, n[2], n)
}

fn from_srgb(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round() as u8
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use rw_api::{SceneCamera, ScenePose};
    use rw_model::SchemaTag;
    use rw_model::components::appearance::resolve;
    use rw_part::mesh::Face;

    /// A box from `lo` to `hi`, faces outward, or inward for a hollow.
    fn block(lo: [f32; 3], hi: [f32; 3], inward: bool, out: &mut MeshFile) {
        for axis in 0..3 {
            for far in [false, true] {
                let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
                let mut ring =
                    [[false, false], [true, false], [true, true], [false, true]].map(|[a, b]| {
                        let mut p = [0.0; 3];
                        p[axis] = if far { hi[axis] } else { lo[axis] };
                        p[u] = if a { hi[u] } else { lo[u] };
                        p[v] = if b { hi[v] } else { lo[v] };
                        p
                    });
                if far == inward {
                    ring.reverse();
                }
                let mut normal = [0.0; 3];
                normal[axis] = if far == inward { -1.0 } else { 1.0 };
                let n = out.positions.len() as u32;
                out.positions.extend(ring);
                out.normals.extend([normal; 4]);
                out.triangles.extend([[n, n + 1, n + 2], [n, n + 2, n + 3]]);
            }
        }
    }

    fn item(name: &str, style: SceneStyle) -> SceneItem {
        SceneItem {
            name: name.into(),
            mesh: name.into(),
            pose: ScenePose::HERE,
            look: resolve(None),
            faces: BTreeMap::new(),
            marked: Default::default(),
            style,
        }
    }

    /// From -y, 12 mm by 12 mm round the origin.
    fn scene(items: Vec<SceneItem>, section: Option<ScenePlane>) -> SceneRequest {
        SceneRequest {
            schema: SchemaTag,
            width: 120,
            height: 120,
            camera: SceneCamera {
                from: [0.0, -1.0, 0.0],
                up: [0.0, 0.0, 1.0],
                center: [0.0; 3],
                height: 12.0,
            },
            section,
            items,
            look: PictureLook::Studio,
            paper: ScenePaper::White,
        }
    }

    /// The pixel 10 px to the mm from the middle.
    fn at(r: &Raster, x: f64, z: f64) -> [u8; 3] {
        let (c, l) = ((60.0 + 10.0 * x) as usize, (60.0 - 10.0 * z) as usize);
        let i = (l * r.width as usize + c) * 4;
        [r.rgba[i], r.rgba[i + 1], r.rgba[i + 2]]
    }

    fn hollow() -> BTreeMap<String, MeshFile> {
        let mut m = MeshFile::default();
        block([-4.0; 3], [4.0; 3], false, &mut m);
        block([-2.0; 3], [2.0; 3], true, &mut m);
        let n = m.triangles.len() as u32;
        m.faces = vec![Face {
            triangles: 0..n,
            name: "all".into(),
            label: String::new(),
        }];
        BTreeMap::from([("box".to_owned(), m)])
    }

    #[test]
    fn a_cut_is_filled_where_there_is_material_and_only_there() {
        let solid = || vec![item("box", SceneStyle::Solid)];
        let whole = draw(&scene(solid(), None), &hollow()).unwrap();
        let paper = at(&whole, 5.0, 5.0);
        assert_eq!(at(&whole, -5.0, 0.0), paper);
        // One flat face, its two triangles without a seam.
        let face = at(&whole, 0.0, 0.0);
        assert_ne!(face, paper);
        for k in 0..39 {
            let k = f64::from(k) / 10.0;
            assert_eq!(at(&whole, k, k), face, "{k}");
            assert_eq!(at(&whole, -k, k), face, "{k}");
        }
        for y in [0.0, 1.0] {
            let cut = ScenePlane {
                normal: [0.0, -1.0, 0.0],
                at: -y,
            };
            let open = draw(&scene(solid(), Some(cut)), &hollow()).unwrap();
            // The hollow shows its far wall, which is flat and of one color.
            let wall = at(&open, 0.0, 0.0);
            for (x, z) in [(1.5, 1.5), (-1.5, 0.3), (0.2, -1.8)] {
                assert_eq!(at(&open, x, z), wall);
            }
            // The material round it is hatched: two colors, neither the wall's.
            let ring: std::collections::BTreeSet<[u8; 3]> = (0..60)
                .map(|k| at(&open, f64::from(k) / 10.0 - 3.0, 3.0))
                .collect();
            assert!(ring.len() >= 2 && !ring.contains(&paper), "{ring:?}");
            assert_eq!(at(&open, 5.0, 0.0), paper);
        }
        // From the side that stays the cut is not seen.
        let away = ScenePlane {
            normal: [0.0, 1.0, 0.0],
            at: 0.0,
        };
        assert_eq!(draw(&scene(solid(), Some(away)), &hollow()).unwrap(), whole);
        // And from its edge half the picture is gone.
        let half = ScenePlane {
            normal: [1.0, 0.0, 0.0],
            at: 0.0,
        };
        let half = draw(&scene(solid(), Some(half)), &hollow()).unwrap();
        assert_eq!((at(&half, -2.0, 0.0), at(&half, 2.0, 0.0)), (face, paper));
    }

    #[test]
    fn what_is_clear_lets_what_is_behind_it_through() {
        let mut meshes = hollow();
        let mut m = MeshFile::default();
        block([-1.0; 3], [1.0; 3], false, &mut m);
        meshes.insert("core".into(), m);
        let mut core = item("core", SceneStyle::Solid);
        core.look.color = [200, 20, 20];
        let red = |r: &Raster| {
            let [r, g, _] = at(r, 0.0, 0.0);
            i32::from(r) - i32::from(g)
        };
        let of = |style| {
            draw(
                &scene(vec![item("box", style), core.clone()], None),
                &meshes,
            )
            .unwrap()
        };
        assert!(red(&of(SceneStyle::Solid)) < 10);
        let clear = red(&of(SceneStyle::Clear));
        assert!(clear > 30, "{clear}");
        // The order they are given in does not matter.
        let mut turned = scene(vec![item("box", SceneStyle::Clear), core.clone()], None);
        turned.items.reverse();
        assert_eq!(
            at(&draw(&turned, &meshes).unwrap(), 0.0, 0.0),
            at(&of(SceneStyle::Clear), 0.0, 0.0)
        );
        // A stand-in is not taken for a part.
        assert_ne!(of(SceneStyle::StandIn), of(SceneStyle::Solid));
    }

    #[test]
    fn a_request_has_one_name_and_one_picture() {
        let a = scene(vec![item("box", SceneStyle::Solid)], None);
        let mut b = a.clone();
        assert_eq!(a.name(), b.name());
        assert_eq!(draw(&a, &hollow()).unwrap(), draw(&b, &hollow()).unwrap());
        b.camera.height = 11.0;
        assert_ne!(a.name(), b.name());
        // It is all there: read back it is the same request.
        let text = serde_json::to_string(&a).unwrap();
        assert_eq!(
            serde_json::from_str::<SceneRequest>(&text).unwrap().name(),
            a.name()
        );
        assert!(draw(&a, &BTreeMap::new()).unwrap_err().contains("box"));
    }
    /// However close the look, a band goes only through what of a line is on it,
    /// and through the same points as the band above it.
    #[test]
    fn a_line_costs_what_is_seen_of_it() {
        let (a, b) = ([-3e5, -1.7e5, 0.0], [5e5, 2.3e5, 8.0]);
        let whole: Vec<[f64; 3]> = (0..=800_000)
            .map(|i| f64::from(i) / 800_000.0)
            .map(|t| [0, 1, 2].map(|k| a[k] + t * (b[k] - a[k])))
            .collect();
        for rows in [0..64_u32, 64..128, 640..700] {
            let mut band = Band::new((3600, 2400), &rows, None, false);
            let (top, high) = (band.top as f64, band.rows as f64);
            let mut got = Vec::new();
            band.along(a, b, 1, |_, p| got.push(p));
            let near = |p: &&[f64; 3]| {
                (-1.0..3601.0).contains(&p[0]) && (top - 1.0..top + high + 1.0).contains(&p[1])
            };
            let wanted: Vec<&[f64; 3]> = whole.iter().filter(near).collect();
            assert!(wanted.iter().all(|p| got.contains(p)), "{rows:?}");
            assert!(
                got.len() <= wanted.len() + 8,
                "{} {}",
                got.len(),
                wanted.len()
            );
        }
        // One that passes by is not gone through at all.
        let mut band = Band::new((3600, 2400), &(0..64), None, false);
        band.along([-9e9, -50.0, 0.0], [9e9, -50.0, 0.0], 1, |_, p| {
            panic!("{p:?}");
        });
    }

    #[test]
    fn an_edge_is_drawn_at_the_closest_look() {
        let mut meshes = hollow();
        for m in meshes.values_mut() {
            m.edges = cube_edges();
        }
        for height in [0.1, 0.001] {
            let mut r = scene(vec![item("box", SceneStyle::Solid)], None);
            r.camera.height = height;
            r.camera.center = [4.0, 0.0, 0.0];
            let p = draw(&r, &meshes).unwrap();
            let [paper, edge, face] = [5.0, -0.05, -5.0].map(|x| at(&p, x, 0.0));
            assert!(edge[0] < face[0] && edge[0] < paper[0], "{edge:?} {face:?}");
        }
    }

    /// The edges of the outer box of [`hollow`], each from corner to corner.
    fn cube_edges() -> Vec<rw_part::mesh::Edge> {
        let corner = |n: usize| [0, 1, 2].map(|k| if n >> k & 1 == 0 { -4.0_f32 } else { 4.0 });
        let pairs = (0..8).flat_map(|a| [1, 2, 4].map(|k| (a, a | k)));
        let pairs = pairs.filter(|(a, b)| a != b);
        pairs
            .map(|(a, b)| rw_part::mesh::Edge {
                name: format!("{a}-{b}"),
                points: vec![corner(a), corner(b)],
            })
            .collect()
    }

    /// Looked at squarely, a cut wall is a line: where it is marked, the line
    /// has its colour, and what is not cut has only its own.
    #[test]
    fn what_is_marked_is_drawn_where_it_is_cut() {
        let mut marked = item("box", SceneStyle::Solid);
        let orange = Pbr {
            color: [240, 138, 36],
            ..resolve(None)
        };
        marked.faces.insert("all".into(), orange);
        let cut = |marked: &SceneItem| {
            let plane = ScenePlane {
                normal: [0.0, -1.0, 0.0],
                at: 0.0,
            };
            draw(&scene(vec![marked.clone()], Some(plane)), &hollow()).unwrap()
        };
        let plain = cut(&marked);
        marked.marked.insert("all".into());
        let shown = cut(&marked);
        for (x, z) in [(4.0, 1.0), (-4.0, -1.0), (2.0, 0.5), (0.5, -2.0)] {
            let [r, g, b] = at(&shown, x, z).map(i32::from);
            assert!(r - g > 60 && g > b, "{x} {z}: {r} {g} {b}");
            assert_ne!(at(&plain, x, z), at(&shown, x, z));
        }
        for (x, z) in [(3.0, 3.0), (5.0, 0.0), (0.0, 0.0)] {
            assert_eq!(at(&plain, x, z), at(&shown, x, z));
        }
    }

    /// On the dark ground the cut is the lightest, what is behind it is faint,
    /// and what is marked has its colour in front of both.
    #[test]
    fn on_the_dark_ground_the_cut_stands_out() {
        let plane = ScenePlane {
            normal: [0.0, -1.0, 0.0],
            at: 0.0,
        };
        let mut req = scene(vec![item("box", SceneStyle::Solid)], Some(plane));
        let name = req.name();
        req.paper = ScenePaper::Dark;
        assert_ne!(req.name(), name);
        let sum = |c: [u8; 3]| c.map(u32::from).iter().sum::<u32>();
        let plain = draw(&req, &hollow()).unwrap();
        assert_eq!(at(&plain, 5.0, 5.0), [0x17, 0x1c, 0x20]);
        let behind = sum(at(&plain, 0.0, 0.0));
        // Walls 20 px thick: the lightest of what a column of them has.
        let most = |x0: f64| {
            let all = (0..20).map(|k| sum(at(&plain, x0 + f64::from(k) / 10.0, 3.0)));
            all.max().unwrap()
        };
        assert!(most(-1.0) > behind + 150, "{} {behind}", most(-1.0));
        assert!(behind > sum(at(&plain, 5.0, 5.0)));
        let line = at(&plain, 4.0, 1.0);
        assert!(sum(line) > most(-1.0), "{line:?}");

        let teal = Pbr {
            color: [79, 216, 204],
            ..resolve(None)
        };
        req.items[0].faces.insert("all".into(), teal);
        req.items[0].marked.insert("all".into());
        let marked = draw(&req, &hollow()).unwrap();
        for (x, z) in [(4.0, 1.0), (-2.0, 0.5)] {
            let [r, g, b] = at(&marked, x, z).map(i32::from);
            assert!(g - r > 60 && b - r > 60, "{x} {z}: {r} {g} {b}");
        }
        assert!(sum(at(&marked, 0.0, 0.0)) > behind + 50);
    }

    /// A plate that looks at the eye, another edge-on beside it, and a lamp
    /// above the second that shines down on it.
    #[test]
    fn at_night_things_are_lit_by_what_gives_off_light() {
        let mut plate = MeshFile::default();
        block([-4.0, 3.0, -4.0], [4.0, 3.5, 4.0], false, &mut plate);
        let mut lamp = MeshFile::default();
        block([1.0, -0.5, -0.5], [2.0, 0.5, 0.5], false, &mut lamp);
        // The one face that shines looks away from the eye, at the plate.
        let faces = (0..6).map(|n| Face {
            triangles: 2 * n..2 * n + 2,
            name: format!("f{n}"),
            label: String::new(),
        });
        lamp.faces = faces.collect();
        let back = (lamp.normals.chunks(4)).position(|n| n[0] == [0.0, 1.0, 0.0]);
        let mut lit = resolve(None);
        lit.emission = [0xff, 0x20, 0x20];
        lit.emission_strength = 3.0;
        let mut one = item("lamp", SceneStyle::Solid);
        one.faces = BTreeMap::from([(format!("f{}", back.unwrap()), lit)]);
        let meshes = BTreeMap::from([("plate".to_owned(), plate), ("lamp".to_owned(), lamp)]);
        let day = scene(vec![item("plate", SceneStyle::Solid), one], None);
        let mut night = day.clone();
        night.look = PictureLook::Night;
        assert_ne!(day.name(), night.name());

        let sum = |c: [u8; 3]| c.map(u32::from).iter().sum::<u32>();
        let (d, n) = (draw(&day, &meshes).unwrap(), draw(&night, &meshes).unwrap());
        assert!(sum(at(&d, -5.0, 5.0)) > 600 && sum(at(&n, -5.0, 5.0)) < 60);
        // The plate is lit beside the lamp, in the lamp's colour, and less so
        // further off. The dark side of the lamp stays dark.
        let (near, far) = (at(&n, 0.6, 0.0), at(&n, -3.5, -3.5));
        assert!(near[0] > 2 * far[0], "{near:?} {far:?}");
        assert!(near[0] > near[1] + 40, "{near:?}");
        assert!(sum(at(&n, 1.5, 0.0)) < sum(near), "the lamp's own back");
        assert_eq!(draw(&night, &meshes).unwrap().rgba, n.rgba);

        // Turned round, it is seen to shine, and there is a glow about it.
        let mut turned = night;
        turned.items[1].pose.turn = [[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]];
        let n = draw(&turned, &meshes).unwrap();
        let (own, about) = (at(&n, -1.5, 0.0), at(&n, -0.8, 0.0));
        assert!(own[0] > 250 && own[0] > own[1], "{own:?}");
        assert!(about[0] > at(&n, 3.5, -3.5)[0], "{about:?}");
    }
}
