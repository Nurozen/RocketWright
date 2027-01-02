//! `export_file` of a custom part: the part by itself, whether or not the
//! rocket has it; where it was drawn, or laid on the printer's bed.
//!
//! STEP comes from the CAD worker, so it can be written by a build without the
//! STEP backend that components need. STL and 3MF go through the same writers
//! as a component's, from the worker's meshes. All of it is asked for before
//! anything is written ([`super::ask`]), and a file is written the way every
//! export is ([`export_parts::deliver`]). DXF and SVG are for a part that is a
//! plate ([`super::flat`]). The app's preview is the same work without the
//! files ([`super::preview`]).

use std::collections::{BTreeMap, HashMap};

use rw_api::{
    ApiError, ApiErrorCode, ExportEntityCount, ExportFileIn, ExportFormat,
    ExportFormatAvailability, ExportInstances, ExportOptionsUsed, ExportOut, ExportPlacement,
    ExportedFile, ExportedSolid, PartThread,
};
use rw_model::PartLook;
use rw_model::components::appearance;
use rw_model::diag::Diagnostic;
use rw_model::parts::{PartUse, used_by};
use rw_part::looks::land;
use rw_part::mesh::MeshFile;
use rw_part::worker::{
    BodyReport, BuildPart, Call, ExportPart, MESH_CHORD_MM, Output, PartBuilt, PartExported,
    PartFormat, Plate,
};
use rw_solid::outline::Outline;
use rw_solid::place::{Rest, bed_offsets, print_place};
use rw_solid::tree::Bbox;
use rw_solid::write::threemf::ThreeMfObject;
use rw_solid::{ExportOptions, MeshSolid};

use super::read::thread;
use super::{Missing, Session, bad_answer, err, refuse_failed, with_hint};
use crate::export_parts::{self, Computed, FileBytes, six};
use crate::layout::sha256_hex;
use crate::session::interop_cmd::export_path;

/// The finest and the coarsest mesh there is a use for, as for components.
const CHORD_MM: std::ops::RangeInclusive<f64> = 0.001..=1.0;

/// The formats a custom part can be written in, on every build; the last two if
/// it is flat.
const FORMATS: [ExportFormat; 5] = [
    ExportFormat::Stl,
    ExportFormat::ThreeMf,
    ExportFormat::Step,
    ExportFormat::Dxf,
    ExportFormat::Svg,
];

pub(super) fn is_drawing(f: ExportFormat) -> bool {
    matches!(f, ExportFormat::Dxf | ExportFormat::Svg)
}

/// The STEP file, or a mesh or a drawing for each body in the order of the
/// bodies.
enum Shape {
    Step(PartExported, Vec<u8>),
    Drawings(Vec<Outline>),
    Meshes(Vec<(MeshSolid, Colors)>),
}

/// One for each triangle; none for a part whose document gives no looks.
pub(super) type Colors = Vec<[u8; 3]>;

/// How far each body is from where it was drawn, in the order of the bodies:
/// first onto the bed, then in the file beside the others.
pub(super) struct Laid {
    rest: Vec<[f64; 3]>,
    row: Vec<[f64; 3]>,
}

impl Laid {
    /// `print`: each body rests on z = 0 with the side down that is down in the
    /// drawing, in the middle of the bed, and those of one 3MF file in a row, as
    /// typed components are.
    pub(super) fn of(i: &ExportFileIn, bodies: &[BodyReport]) -> Result<Self, ApiError> {
        let still = vec![[0.0; 3]; bodies.len()];
        if i.placement != Some(ExportPlacement::Print) || is_drawing(i.format) {
            return Ok(Self {
                rest: still.clone(),
                row: still,
            });
        }
        let failed = |e: rw_solid::SolidError| export_parts::api_error(&e);
        let mut rest = Vec::with_capacity(bodies.len());
        for b in bodies {
            let drawn = Bbox {
                min: b.min,
                max: b.max,
            };
            let place = print_place(Rest::AsBuilt, &drawn).map_err(failed)?;
            rest.push(place.map(|row| row[3]));
        }
        let row = if i.format == ExportFormat::ThreeMf {
            let boxes: Vec<Bbox> = (bodies.iter().zip(&rest))
                .map(|(b, by)| Bbox {
                    min: moved(b.min, *by),
                    max: moved(b.max, *by),
                })
                .collect();
            bed_offsets(&boxes).map_err(failed)?
        } else {
            still
        };
        Ok(Self { rest, row })
    }

    /// The box of the body `n` in the file.
    pub(super) fn span(&self, n: usize, b: &BodyReport) -> [[f64; 3]; 2] {
        [b.min, b.max].map(|p| moved(moved(p, self.rest[n]), self.row[n]))
    }

    /// Where the body `n` goes on the bed, in the end.
    pub(super) fn by(&self, n: usize) -> [f64; 3] {
        moved(self.rest[n], self.row[n])
    }
}

fn moved(p: [f64; 3], by: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|a| p[a] + by[a] + 0.0)
}

/// The names of the solids of a part with `bodies` bodies.
pub(super) fn solid_name(id: &str, bodies: usize, n: usize) -> String {
    match bodies {
        1 => id.to_owned(),
        _ => format!("{id}-part{}", n + 1),
    }
}

impl Session {
    pub(crate) fn export_part(&mut self, i: &ExportFileIn) -> Result<ExportOut, ApiError> {
        self.catch_up();
        if !i.dry_run {
            self.require_writable()?;
        }
        let id = i.part.as_deref().unwrap_or_default();
        let chord = gate(i)?;
        let options = options(i, chord, self.bed_mm())?;
        let target = export_path(i)?;
        let (used, name_of) = self.exported_use(i)?;
        let looked = self.look_now_at(&used)?;
        let built =
            (looked.built).ok_or_else(|| bad_answer("a part was looked at and is not there"))?;
        let doc = self.document(id)?;
        refuse_failed(id, doc, &built)?;
        let name = doc.name.clone();

        let flat = self.flat(i, id, &looked.request, &built)?;
        let shape = if i.format == ExportFormat::Step {
            let format = PartFormat::Step {
                product: name.clone(),
            };
            let (said, bytes) = self.exported(looked.request, format)?;
            Shape::Step(said, bytes)
        } else if is_drawing(i.format) {
            let plates = flat.clone().map_err(|why| not_flat(&why))?;
            let drawn = plates
                .iter()
                .map(|p| self.drawing(&looked.request, p, chord));
            Shape::Drawings(drawn.collect::<Result<_, _>>()?)
        } else {
            Shape::Meshes(self.meshed(id, looked.request, &built, chord)?)
        };
        let names = (&*self.model.name, &*name);
        let computed = files(i, &name_of, names, &built, chord, options.bed_mm, shape)?;

        // The rocket's hash says nothing of a part, so the digest does.
        let digest = {
            let plain = export_parts::options_digest(i, None, None, Some(&options));
            let revision = self.part_revision(id).unwrap_or_default();
            sha256_hex(format!("{plain}\npart {id} {revision}").as_bytes())
        };
        let hash = self.model.model_hash.clone();
        let names: Vec<String> = computed.files.iter().map(|f| f.name.clone()).collect();
        export_parts::check_approved(i, &hash, &names, &digest)?;
        let targets = export_parts::targets(&self.root, target, &names, i.allow_outside)?;
        let mut out = export_parts::deliver(computed, &targets, i.dry_run)?;
        out.threads = self.threads(id, &built);
        if i.components.is_empty() {
            out.diagnostics.extend(self.own_values(id));
        }
        out.options = Some(options);
        out.formats = formats(flat.err());
        let can = out.formats.iter().filter(|f| f.writable);
        out.writable_formats = can.map(|f| f.format).collect();
        out.approval = Some(export_parts::approval(&hash, names, digest));
        Ok(out)
    }

    /// The use of the part `i` is about, and what its files are named after: the
    /// part as its document has it, or as the component in `components` does.
    pub(super) fn exported_use(&self, i: &ExportFileIn) -> Result<(PartUse, String), ApiError> {
        let id = i.part.as_deref().unwrap_or_default();
        // What is wrong with the document comes first.
        self.document(id)?;
        let Some(c) = i.components.first() else {
            return Ok((PartUse::plain(id), id.to_owned()));
        };
        let placed = super::placed(&self.model).find(|(name, _)| name == c);
        match placed {
            Some((_, p)) if p.document == id && p.key.is_some() => Ok((used_by(p), c.clone())),
            Some((_, p)) if p.document == id => Err(with_hint(
                err(
                    ApiErrorCode::InvalidInput,
                    format!("the values `{c}` gives the part `{id}` cannot be used"),
                ),
                "design_check says what is wrong with them",
            )),
            _ => {
                let by = self.placed_by(id);
                let by: Vec<String> = by.iter().map(|c| format!("`{c}`")).collect();
                Err(with_hint(
                    err(
                        ApiErrorCode::InvalidInput,
                        format!("`{c}` does not place the part `{id}`"),
                    ),
                    match by.is_empty() {
                        true => format!("no component places `{id}`; leave `components` out"),
                        false => format!("it is placed by {}", by.join(", ")),
                    },
                ))
            }
        }
    }

    /// That components have the part `id` at values its document does not have:
    /// a file of the document is then not the part that is in the rocket.
    fn own_values(&self, id: &str) -> Option<Diagnostic> {
        let plain = self.model.parts.get(id)?.key.as_ref();
        let other: Vec<(&str, String)> = (super::placed(&self.model))
            .filter(|(_, p)| p.document == id && p.key.is_some() && p.key.as_ref() != plain)
            .map(|(c, p)| (c, used_by(p).id()))
            .collect();
        let (first, _) = *other.first().as_ref()?;
        let each: Vec<String> = (other.iter())
            .map(|(c, values)| format!("`{c}` has {values}"))
            .collect();
        let what = format!(
            "the file has the part `{id}` with the values of its document; in the rocket {}",
            each.join("; ")
        );
        let hint = format!(
            "to export it as `{first}` has it, give `components` [\"{first}\"] too \
             (--component {first})"
        );
        Some(
            rw_solid::diag::warning(rw_solid::diag::W_OWN_VALUES, Some(first), what)
                .with_hint(hint),
        )
    }

    /// The bodies of the part `id` as the writers take them.
    pub(super) fn meshed(
        &mut self,
        id: &str,
        part: BuildPart,
        built: &PartBuilt,
        chord: f64,
    ) -> Result<Vec<(MeshSolid, Colors)>, ApiError> {
        let kept = (self.kept_meshes(built)).filter(|_| chord == MESH_CHORD_MM);
        let files = match kept {
            Some(files) => files,
            None => {
                let format = PartFormat::Mesh { chord_mm: chord };
                let (said, bytes) = self.exported(part, format)?;
                split(built, &said, &bytes)?
            }
        };
        let looks = land(self.document(id)?, &built.bodies, &built.named).looks;
        let solids = built.bodies.iter().zip(&files);
        solids.map(|(b, f)| solid(b, f, &looks)).collect()
    }

    /// The threads the part has, cut or only told: no file says what they are.
    fn threads(&self, id: &str, built: &PartBuilt) -> Vec<PartThread> {
        let features = self.store.part(id).into_iter().flat_map(|d| &d.features);
        let named = features.filter_map(|f| {
            let report = built.features.iter().find(|r| r.id == f.id)?;
            Some(thread(report.thread.as_deref()?, Some(f.name.clone())))
        });
        named.collect()
    }

    /// The plates a drawing of the part is made from, or why it has none. A dry
    /// run is to say so for every format, but goes on when nobody can: the
    /// ticket is then a `spare` one.
    fn flat(
        &mut self,
        i: &ExportFileIn,
        id: &str,
        part: &BuildPart,
        built: &PartBuilt,
    ) -> Result<Result<Vec<Plate>, String>, ApiError> {
        let unknown = || Ok(Err("whether this one is was not looked at".to_owned()));
        if is_drawing(i.format) {
            return self.plates(id, part, built);
        }
        if !i.dry_run || !matches!(self.parts.missing, Missing::Ask { meshes: true, .. }) {
            return unknown();
        }
        let flat = self.plates(id, part, built);
        if let (Err(_), Some(t)) = (&flat, &mut self.parts.ticket) {
            t.spare = true;
        }
        flat
    }

    /// The meshes of a build, when every one is still at hand.
    fn kept_meshes(&self, built: &PartBuilt) -> Option<Vec<Vec<u8>>> {
        (built.bodies.iter())
            .map(|b| {
                let m = built.meshes.iter().find(|m| m.body == b.name)?;
                self.parts.cache.meshes.read(&m.key)
            })
            .collect()
    }

    fn exported(
        &mut self,
        part: BuildPart,
        format: PartFormat,
    ) -> Result<(PartExported, Vec<u8>), ApiError> {
        let call = Call::ExportPart(Box::new(ExportPart { part, format }));
        let answer = self.ask(call)?;
        match &answer.output {
            Output::PartExported(said) => Ok((said.clone(), answer.payload.clone())),
            _ => Err(bad_answer(
                "the worker answered an export with something else",
            )),
        }
    }
}

const NEEDS_FLAT: &str = "DXF and SVG need a flat part";

pub(super) fn not_flat(why: &str) -> ApiError {
    with_hint(
        err(ApiErrorCode::InvalidInput, format!("{NEEDS_FLAT}: {why}")),
        "export it as stl, 3mf or step",
    )
}

/// Refuses what does not go with a custom part; the chord of its meshes.
pub(super) fn gate(i: &ExportFileIn) -> Result<f64, ApiError> {
    let wrong = |message: String, hint: &str| {
        Err(with_hint(err(ApiErrorCode::InvalidInput, message), hint))
    };
    if !FORMATS.contains(&i.format) {
        return wrong(
            format!("a custom part cannot be written as {}", i.format.name()),
            "export it as stl, 3mf or step, or a flat part as dxf or svg",
        );
    }
    let step = i.format == ExportFormat::Step;
    let refused = (i.part_options().into_iter()).find(|o| match *o {
        "part" | "bed" => false,
        // The one that places the part, for its values ([`Session::exported_use`]).
        "components" => i.components.len() != 1,
        "tolerance" => step,
        // The worker writes it, and it turns and moves nothing.
        "placement" => step && i.placement == Some(ExportPlacement::Print),
        "instances" => i.instances != Some(ExportInstances::One),
        _ => true,
    });
    match refused {
        None => {}
        Some("components") => {
            return wrong(
                "`part` is given with several `components`".to_owned(),
                "give the one component whose values the part is to have, and export other \
                 components in another call",
            );
        }
        Some("tolerance") => {
            return wrong(
                "`tolerance` is for meshes and drawings; a STEP file has the exact surfaces"
                    .to_owned(),
                "leave it out, or export another format",
            );
        }
        Some("placement") => {
            return wrong(
                "a STEP file has a custom part where it was drawn".to_owned(),
                "leave `placement` out, or export stl or 3mf to print it",
            );
        }
        Some(o) => {
            return wrong(
                format!("`{o}` does not apply to a custom part"),
                "leave it out; `placement`, `bed` and `tolerance` are the options of one",
            );
        }
    }
    let Some(chord) = export_parts::optional_length(i.tolerance.as_ref(), "tolerance")? else {
        return Ok(MESH_CHORD_MM);
    };
    let chord = six(chord * 1000.0);
    if !CHORD_MM.contains(&chord) {
        return wrong(
            format!("`tolerance` is {chord} mm; it must be between 0.001 mm and 1 mm"),
            "0.02 mm, the default, is finer than a printer's layers",
        );
    }
    Ok(chord)
}

/// `bed`: the project's, for a call that names none.
fn options(i: &ExportFileIn, chord: f64, bed: [f64; 3]) -> Result<ExportOptionsUsed, ApiError> {
    let d = ExportOptions::default();
    let bed_mm = match &i.bed {
        None => bed,
        Some(sides) => {
            let mut bed = [0.0; 3];
            for (to, side) in bed.iter_mut().zip(sides) {
                let metres = export_parts::optional_length(Some(side), "bed")?;
                *to = six(metres.unwrap_or_default() * 1000.0);
            }
            if !bed.iter().all(|v| v.is_finite() && *v > 0.0) {
                return Err(with_hint(
                    err(
                        ApiErrorCode::InvalidInput,
                        "every side of the bed must be more than 0 mm",
                    ),
                    "give the printer's size, such as [\"256 mm\", \"256 mm\", \"256 mm\"]",
                ));
            }
            bed
        }
    };
    Ok(ExportOptionsUsed {
        placement: i.placement.unwrap_or(ExportPlacement::Design),
        tolerance_mm: match i.format {
            ExportFormat::Step => 0.0,
            _ => chord,
        },
        tab_slots: false,
        slot_clearance_mm: 0.0,
        instances: ExportInstances::One,
        merge: false,
        include_children: false,
        min_wall_mm: d.min_wall_mm,
        bed_mm,
        assembly: false,
    })
}

/// `round`: why there is no drawing of the part.
fn formats(round: Option<String>) -> Vec<ExportFormatAvailability> {
    let of = |format: ExportFormat| {
        let reason = round.clone().filter(|_| is_drawing(format));
        ExportFormatAvailability {
            format,
            writable: reason.is_none(),
            reason: reason
                .map(|why| format!("{NEEDS_FLAT}: {why}. Export it as STL, 3MF or STEP.")),
        }
    };
    FORMATS.into_iter().map(of).collect()
}

/// The mesh of each body of `built`, in their order.
fn split(built: &PartBuilt, said: &PartExported, bytes: &[u8]) -> Result<Vec<Vec<u8>>, ApiError> {
    let mut found: BTreeMap<&str, &[u8]> = BTreeMap::new();
    let mut rest = bytes;
    for f in &said.files {
        let cut = usize::try_from(f.bytes)
            .ok()
            .and_then(|n| rest.split_at_checked(n));
        let Some((file, after)) = cut else {
            return Err(bad_answer("the worker sent less of a file than it said"));
        };
        rest = after;
        found.insert(f.body.as_deref().unwrap_or_default(), file);
    }
    (built.bodies.iter())
        .map(|b| found.get(b.name.as_str()).map(|f| f.to_vec()))
        .collect::<Option<_>>()
        .ok_or_else(|| bad_answer("the worker left a body out of the export"))
}

/// The mesh of `b` as the writers take it. In the file every face has corners
/// of its own; here those in one place are one, so that the surface closes.
///
/// Its colours are what its document says: which component places it, and so of
/// what it is made there, is not known here. A face that glows keeps the colour
/// it has in the dark.
fn solid(b: &BodyReport, file: &[u8], looks: &[PartLook]) -> Result<(MeshSolid, Colors), ApiError> {
    let mesh = MeshFile::decode(file)
        .map_err(|e| bad_answer(&format!("the mesh of `{}` does not read: {e}", b.label)))?;
    let mut at: HashMap<[u32; 3], u32> = HashMap::new();
    let mut positions: Vec<[f64; 3]> = Vec::new();
    let mut place: Vec<u32> = Vec::with_capacity(mesh.positions.len());
    for p in &mesh.positions {
        // One zero, or a corner on a plane through the origin is two.
        let p = p.map(|x| x + 0.0);
        let next = positions.len() as u32;
        let n = *at.entry(p.map(f32::to_bits)).or_insert(next);
        if n == next {
            positions.push(p.map(f64::from));
        }
        place.push(n);
    }
    let mut triangles = Vec::with_capacity(mesh.triangles.len());
    let mut colors = Vec::new();
    for f in &mesh.faces {
        let color = appearance::face(None, looks, &b.name, &f.name).color;
        let of = &mesh.triangles[f.triangles.start as usize..f.triangles.end as usize];
        let whole = (of.iter())
            .map(|t| t.map(|v| place[v as usize]))
            .filter(|[a, b, c]| a != b && b != c && a != c);
        triangles.extend(whole);
        if !looks.is_empty() {
            colors.resize(triangles.len(), color);
        }
    }
    let solid = MeshSolid {
        positions,
        triangles,
        volume: b.volume,
        area: b.area,
        bbox: Bbox {
            min: b.min,
            max: b.max,
        },
        parts: 1,
    };
    Ok((solid, colors))
}

/// What to do about a mesh that no file takes. One that is closed all over and
/// has an edge with more than two sides is right for a part that has a web of no
/// thickness there, which is no solid to a printer.
fn unwritten(why: &str) -> &'static str {
    if why.contains(": 0 edge(s) have no opposite edge") {
        "two features of the part touch along a line and leave a wall of no thickness there. Move \
         them apart, or let them overlap so that there is an opening"
    } else {
        "export it as step, and tell us: this is a fault of the CAD worker"
    }
}

/// The files of the export and what is in them. `names`: the project's and the
/// part's.
fn files(
    i: &ExportFileIn,
    id: &str,
    names: (&str, &str),
    built: &PartBuilt,
    tolerance: f64,
    bed_mm: [f64; 3],
    shape: Shape,
) -> Result<Computed, ApiError> {
    let (project, part) = names;
    let mut out = ExportOut::default();
    let mut files: Vec<FileBytes> = Vec::new();
    let mut add = |out: &mut ExportOut, name: String, bytes: Vec<u8>, solids: Vec<String>| {
        out.files.push(ExportedFile {
            path: name.clone(),
            bytes: bytes.len() as u64,
            sha256: sha256_hex(&bytes),
            component_ids: Vec::new(),
            solids,
            entities: Vec::new(),
        });
        files.push(FileBytes { name, bytes });
    };
    let several = built.bodies.len() > 1;
    let named = |n: usize| solid_name(id, built.bodies.len(), n);
    match shape {
        Shape::Step(said, bytes) => {
            let s = &built.summary;
            let by_surface = said.files.first().map(|f| f.faces_by_surface.clone());
            let by_surface = by_surface.unwrap_or_default();
            out.solids.push(ExportedSolid {
                parts: s.bodies,
                faces: Some(by_surface.values().sum()),
                faces_by_surface: by_surface,
                ..told(id.to_owned(), s.volume, s.min, s.max)
            });
            add(&mut out, format!("{id}.step"), bytes, vec![id.to_owned()]);
        }
        Shape::Drawings(drawings) => {
            for (n, (b, outline)) in built.bodies.iter().zip(&drawings).enumerate() {
                let written = match i.format {
                    ExportFormat::Dxf => rw_solid::write::dxf(outline, tolerance),
                    _ => rw_solid::write::svg(outline, tolerance),
                };
                let written = written.map_err(|e| export_parts::api_error(&e))?;
                // The drawing's own frame, as for a component; the volume is the
                // part's.
                let (lo, hi) = outline.bbox();
                let size = [hi[0] - lo[0], hi[1] - lo[1], 0.0];
                let name = named(n);
                out.solids
                    .push(told(name.clone(), b.volume, [0.0; 3], size));
                let file = format!("{name}.{}", i.format.name());
                add(&mut out, file, written.text.into_bytes(), vec![name]);
                if let Some(f) = out.files.last_mut() {
                    f.entities = (written.entities.into_iter())
                        .map(|e| ExportEntityCount {
                            layer: e.layer,
                            kind: e.kind,
                            count: e.count,
                        })
                        .collect();
                }
            }
        }
        Shape::Meshes(mut solids) => {
            let laid = Laid::of(i, &built.bodies)?;
            for (n, (b, (m, _))) in built.bodies.iter().zip(&mut solids).enumerate() {
                let [min, max] = laid.span(n, b);
                out.solids.push(ExportedSolid {
                    triangles: Some(m.triangles.len() as u64),
                    ..told(named(n), b.volume, min, max)
                });
                let by = laid.rest[n];
                for p in &mut m.positions {
                    *p = moved(*p, by);
                }
                m.bbox = Bbox {
                    min: moved(b.min, by),
                    max: moved(b.max, by),
                };
            }
            if i.placement == Some(ExportPlacement::Print) {
                out.diagnostics = (out.solids.iter())
                    .filter_map(|s| rw_solid::diag::too_big(&s.name, None, s.size_mm, bed_mm))
                    .collect();
                if let ([first, .., last], ExportFormat::ThreeMf) = (&*out.solids, i.format) {
                    let long = last.max_mm[0] - first.min_mm[0];
                    let file = format!("{id}.3mf");
                    let row = rw_solid::diag::bed_row(&file, None, solids.len(), long, bed_mm);
                    out.diagnostics.extend(row);
                }
            }
            let failed = |e: rw_solid::SolidError| {
                let mut e = export_parts::api_error(&e);
                e.message = format!("the mesh of `{id}` cannot be written: {}", e.message);
                e.hint = Some(unwritten(&e.message).into());
                e
            };
            if i.format == ExportFormat::Stl {
                for (n, (m, _)) in solids.iter().enumerate() {
                    let name = named(n);
                    let written = rw_solid::write::stl(m, &name).map_err(failed)?;
                    out.solids[n].triangles = Some(u64::from(written.triangles));
                    add(&mut out, format!("{name}.stl"), written.bytes, vec![name]);
                }
            } else {
                let objects: Vec<String> = (built.bodies.iter())
                    .map(|b| match several {
                        true => format!("{part}: {}", b.label),
                        false => part.to_owned(),
                    })
                    .collect();
                let listed: Vec<ThreeMfObject<'_>> = (objects.iter().zip(&solids))
                    .zip(&laid.row)
                    .map(|((name, (solid, colors)), row)| ThreeMfObject {
                        name,
                        solid,
                        offset_mm: *row,
                        colors,
                    })
                    .collect();
                let file = format!("{id}.3mf");
                let xml = export_parts::threemf_xml(project, &file, &listed).map_err(failed)?;
                let bytes = export_parts::threemf_zip(&file, &xml)?;
                add(
                    &mut out,
                    file,
                    bytes,
                    (0..solids.len()).map(named).collect(),
                );
            }
        }
    }
    Ok(Computed { out, files })
}

fn told(name: String, volume: f64, min: [f64; 3], max: [f64; 3]) -> ExportedSolid {
    ExportedSolid {
        name,
        component_ids: Vec::new(),
        instance: None,
        instance_count: None,
        size_mm: [0, 1, 2].map(|a| six(max[a] - min[a])),
        min_mm: min.map(six),
        max_mm: max.map(six),
        volume_mm3: six(volume),
        parts: 1,
        triangles: None,
        cuts: 0,
        tab_slots: 0,
        faces: None,
        faces_by_surface: BTreeMap::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two boxes that share an edge, and one of them with a side gone.
    #[test]
    fn a_web_of_no_thickness_is_the_parts_fault_and_an_open_mesh_ours() {
        let corner = |i: u32| [0, 1, 2].map(|k| f64::from(i >> k & 1));
        let sides = [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ];
        // The second is off by one in x and y and has two corners of the first.
        let other = |i: u32| match i {
            0 => 3,
            4 => 7,
            i => i + 8,
        };
        let mut positions: Vec<[f64; 3]> = (0..8).map(corner).collect();
        positions.extend((0..8).map(|i| {
            let [x, y, z] = corner(i);
            [x + 1.0, y + 1.0, z]
        }));
        let cut = |[a, b, c, d]: [u32; 4]| [[a, b, c], [a, c, d]];
        let mut triangles: Vec<[u32; 3]> = sides.into_iter().flat_map(cut).collect();
        triangles.extend(sides.map(|s| s.map(other)).into_iter().flat_map(cut));
        let mut m = MeshSolid {
            positions,
            triangles,
            volume: 2.0,
            area: 12.0,
            bbox: Bbox {
                min: [0.0; 3],
                max: [2.0, 2.0, 1.0],
            },
            parts: 1,
        };
        let hint = |m: &MeshSolid| unwritten(&rw_solid::write::stl(m, "it").unwrap_err().message);
        assert!(hint(&m).contains("no thickness"), "{}", hint(&m));
        m.triangles.pop();
        assert!(hint(&m).contains("fault of the CAD worker"));
    }
}
