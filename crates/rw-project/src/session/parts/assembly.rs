//! `export_file` with `assembly`: the rocket, or some of it, as one STEP file in
//! which every solid is named after its component and sits where the component
//! does, in the rocket's own axes.
//!
//! The CAD worker writes the file, also when no custom part is in it: the STEP
//! backend of a component's own export writes one solid a file. What it says it
//! wrote is compared with the evaluated project before the file is delivered
//! ([`compare`]).

use std::collections::{BTreeMap, BTreeSet};

use rw_api::{
    ApiError, ApiErrorCode, ExportFileIn, ExportFormat, ExportFormatAvailability, ExportInstances,
    ExportOptionsUsed, ExportOut, ExportPlacement, ExportSkipped, ExportedFile, ExportedSolid,
};
use rw_geom::Geometry;
use rw_model::parts::{PartUse, Rocket, used_by};
use rw_model::{EvalComponent, EvalShape, EvaluatedModel, MountStatus, PlacedPart};
use rw_part::worker::{
    BodyReport, Call, ComponentShape, ExportSolids, Motion, Output, PlacedSolid, STAY, SolidScene,
    SolidSource, SolidsExported,
};
use rw_solid::ExportOptions;
use rw_solid::plan::children_of;
use rw_solid::produce::exportable;

use super::ask::GaveUp;
use super::settle::request;
use super::solids::{apply, boxed, typed};
use super::{Session, bad_answer, err, refuse_failed, shapes, with_hint};
use crate::export_parts::{self, Computed, FileBytes, six};
use crate::layout::sha256_hex;
use crate::session::interop_cmd::export_path;

/// The file, when `path` names a folder or nothing.
const FILE: &str = "rocket.step";

/// How far a box of the kernel's may be from the one the project has, in mm. A
/// kernel's box is a little wide of a curved face.
const BOX_MM: f64 = 0.05;
/// And its volume, as a share of it.
const VOLUME: f64 = 1e-4;

/// One solid of the file, and what the project says of it.
struct Wanted {
    told: ExportedSolid,
    min: [f64; 3],
    max: [f64; 3],
    /// Of a custom part: its volume, and that the box is the solid's own. That
    /// of a component is only one that all its copies are in.
    volume: Option<f64>,
}

impl Session {
    pub(crate) fn export_assembly(&mut self, i: &ExportFileIn) -> Result<ExportOut, ApiError> {
        self.catch_up();
        if !i.dry_run {
            self.require_writable()?;
        }
        let options = gate(i)?;
        let target = export_path(i)?;
        let mut model = self.export_model(i.config.as_deref())?;
        let (ids, skipped) = selection(&model, i)?;
        let names: Vec<&str> = ids.iter().map(String::as_str).collect();
        let scope = export_parts::Scope::Assembly {
            ids: &names,
            slots: options.tab_slots,
        };
        export_parts::refuse_model_errors(&model, scope)?;
        if self.build_placed(&model, &ids)? {
            model = self.export_model(i.config.as_deref())?;
        }
        let (scene, wanted) = self.assembled(&model, &ids, &options)?;
        let product = match self.model.name.trim() {
            "" => "Rocket".to_owned(),
            name => name.to_owned(),
        };
        let answer = self.ask(Call::ExportSolids(Box::new(ExportSolids {
            scene,
            product,
        })))?;
        let Output::SolidsExported(said) = &answer.output else {
            return Err(bad_answer(
                "the worker answered an export with something else",
            ));
        };
        let solids = compare(wanted, said)?;

        let file = ExportedFile {
            path: FILE.to_owned(),
            bytes: answer.payload.len() as u64,
            sha256: sha256_hex(&answer.payload),
            component_ids: ids,
            solids: solids.iter().map(|s| s.name.clone()).collect(),
            entities: Vec::new(),
        };
        let computed = Computed {
            out: ExportOut {
                files: vec![file],
                solids,
                skipped: skipped.iter().map(|s| s.id.clone()).collect(),
                skipped_reasons: skipped,
                ..ExportOut::default()
            },
            files: vec![FileBytes {
                name: FILE.to_owned(),
                bytes: answer.payload.clone(),
            }],
        };
        let digest = export_parts::options_digest(i, model.config.as_deref(), None, Some(&options));
        let files = [FILE.to_owned()];
        export_parts::check_approved(i, &model.model_hash, &files, &digest)?;
        let targets = export_parts::targets(&self.root, target, &files, i.allow_outside)?;
        let mut out = export_parts::deliver(computed, &targets, i.dry_run)?;
        out.options = Some(options);
        out.formats = vec![ExportFormatAvailability {
            format: ExportFormat::Step,
            writable: true,
            reason: None,
        }];
        out.writable_formats = vec![ExportFormat::Step];
        out.approval = Some(export_parts::approval(
            &model.model_hash,
            files.to_vec(),
            digest,
        ));
        Ok(out)
    }

    /// Has the custom parts of `ids` built that are not, and refuses one that is
    /// without a feature of its document. True when the project has a row more
    /// for it.
    fn build_placed(&mut self, model: &EvaluatedModel, ids: &[String]) -> Result<bool, ApiError> {
        let mut uses: BTreeMap<String, (PartUse, bool)> = BTreeMap::new();
        for (_, p) in super::placed(model).filter(|(id, _)| ids.iter().any(|i| i == id)) {
            let used = used_by(p);
            uses.insert(used.id(), (used, p.solid.is_none()));
        }
        let mut filed = false;
        for (id, (used, waits)) in uses {
            let doc = self.document(&used.document)?.clone();
            let looked = self.look_at(&used, &doc, GaveUp::IsAnError, false)?;
            if let Some(built) = &looked.built {
                refuse_failed(&used.document, &doc, built)?;
            }
            filed |= waits && self.file_built(&id);
        }
        Ok(filed)
    }

    /// The solids to write, and what is known of each.
    fn assembled(
        &self,
        model: &EvaluatedModel,
        ids: &[String],
        options: &ExportOptionsUsed,
    ) -> Result<(SolidScene, Vec<Wanted>), ApiError> {
        let geometry = rw_geom::build(model);
        let rocket = Rocket::new(self.library.eval_sources(self.store.sources()), model);
        let mut scene = SolidScene {
            parts: Vec::new(),
            shapes: Vec::new(),
            solids: Vec::new(),
        };
        let mut wanted = Vec::new();
        for id in ids {
            let Some(c) = model.components.iter().find(|c| c.id == *id) else {
                continue;
            };
            match &c.shape {
                EvalShape::Part(p) => {
                    self.custom(c, p, &geometry, &rocket, &mut scene, &mut wanted)?;
                }
                _ => component(model, c, &geometry, options, &mut scene, &mut wanted)?,
            }
        }
        Ok((scene, wanted))
    }

    fn custom(
        &self,
        c: &EvalComponent,
        p: &PlacedPart,
        geometry: &Geometry,
        rocket: &Rocket,
        scene: &mut SolidScene,
        wanted: &mut Vec<Wanted>,
    ) -> Result<(), ApiError> {
        let id = &c.id;
        let not_there = |what: String, hint: &str| {
            Err(with_hint(
                err(ApiErrorCode::InvalidInput, format!("`{id}` {what}")),
                hint,
            ))
        };
        if (p.mount.as_ref()).is_some_and(|m| m.status != MountStatus::Current) {
            return not_there(
                "is not where its mount puts it yet".to_owned(),
                "design_check says what the mount waits for (RW-W153); build it with \
                 `rw part build`, or export again in a moment",
            );
        }
        let pin = self.cad.kernel_pin();
        let request = p.key.as_deref().and_then(|key| {
            let request = request(&self.store, rocket, &used_by(p), key, pin);
            request.filter(|_| p.solid.is_some())
        });
        let (Some(request), Some(solid)) = (request, &p.solid) else {
            return not_there(
                format!("places the part `{}`, which is not built", p.document),
                "design_check says what is wrong with it; `rw part build` builds what is only waiting",
            );
        };
        let part = (scene.parts.iter().position(|r| r.key == request.key)).unwrap_or_else(|| {
            scene.parts.push(request);
            scene.parts.len() - 1
        }) as u32;
        let copies = (geometry.components.iter())
            .find(|g| g.id == *id)
            .map_or(&[][..], |g| &g.instances);
        let pose = p.pose(c.x_fore);
        for (n, copy) in copies.iter().enumerate() {
            let at = super::rocket::at(&pose, copy);
            let at: Motion = [0, 1, 2].map(|i| {
                let [x, y, z] = at.turn[i];
                [x, y, z, at.at[i]]
            });
            let name = named(id, copies.len(), n, 1, 0);
            let corners = solid.corners().into_iter();
            let (min, max) = boxed(corners.map(|q| apply(&at, q.map(|v| v * 1000.0))));
            scene.solids.push(PlacedSolid {
                id: name.clone(),
                of: SolidSource::Part { part, body: None },
                pose: at,
            });
            wanted.push(Wanted {
                told: told(name, id, copies.len(), n),
                min,
                max,
                volume: Some(solid.volume * 1e9),
            });
        }
        Ok(())
    }
}

/// A component's solids, each under the name its own export would give it.
fn component(
    model: &EvaluatedModel,
    c: &EvalComponent,
    geometry: &Geometry,
    options: &ExportOptionsUsed,
    scene: &mut SolidScene,
    wanted: &mut Vec<Wanted>,
) -> Result<(), ApiError> {
    let reach = (geometry.components.iter().find(|g| g.id == c.id)).and_then(|g| typed(c, g));
    let slots = options.tab_slots.then_some(options.slot_clearance_mm);
    let copies = shapes::each(model, &c.id, slots).map_err(|e| export_parts::api_error(&e))?;
    let (instances, bodies) = (copies.instances, copies.bodies);
    for s in copies.solids {
        let name = named(&c.id, instances, s.instance, bodies, s.body);
        scene.shapes.push(ComponentShape {
            id: name.clone(),
            solids: vec![s.solid],
        });
        scene.solids.push(PlacedSolid {
            id: name.clone(),
            of: SolidSource::Shape {
                shape: scene.shapes.len() as u32 - 1,
            },
            pose: STAY,
        });
        let (min, max) = match &reach {
            Some(b) => (b.min, b.max),
            None => ([f64::NEG_INFINITY; 3], [f64::INFINITY; 3]),
        };
        wanted.push(Wanted {
            told: ExportedSolid {
                cuts: s.cuts,
                tab_slots: s.slots,
                ..told(name, &c.id, instances, s.instance)
            },
            min,
            max,
            volume: None,
        });
    }
    Ok(())
}

/// `<id>`, with `-<n>` for one of several copies and `-part<k>` for one of
/// several bodies, as [`rw_solid::plan`] names what it plans.
fn named(id: &str, copies: usize, n: usize, bodies: usize, k: usize) -> String {
    let mut name = id.to_owned();
    if copies > 1 {
        name.push_str(&format!("-{}", n + 1));
    }
    if bodies > 1 {
        name.push_str(&format!("-part{}", k + 1));
    }
    name
}

fn told(name: String, id: &str, copies: usize, n: usize) -> ExportedSolid {
    let several = copies > 1;
    ExportedSolid {
        name,
        component_ids: vec![id.to_owned()],
        instance: several.then_some(n as u32 + 1),
        instance_count: several.then_some(copies as u32),
        size_mm: [0.0; 3],
        min_mm: [0.0; 3],
        max_mm: [0.0; 3],
        volume_mm3: 0.0,
        parts: 0,
        triangles: None,
        cuts: 0,
        tab_slots: 0,
        faces: None,
        faces_by_surface: BTreeMap::new(),
    }
}

/// What the worker says is in the file, put beside what the project says should
/// be: every solid is there once, under its name, in its place, and nothing else
/// is. A file that is not so is not delivered.
fn compare(wanted: Vec<Wanted>, said: &SolidsExported) -> Result<Vec<ExportedSolid>, ApiError> {
    let mut left: Vec<&BodyReport> = said.bodies.iter().collect();
    let mut out = Vec::new();
    for w in wanted {
        let name = w.told.name.as_str();
        let own = |b: &BodyReport| {
            // The further bodies of a solid are `<name>.2` and on.
            (b.name.strip_prefix(name)).is_some_and(|rest| {
                let n = rest.strip_prefix('.');
                rest.is_empty() || n.is_some_and(|n| n.parse::<u32>().is_ok())
            })
        };
        let (mine, rest): (Vec<_>, Vec<_>) = left.into_iter().partition(|b| own(b));
        left = rest;
        if mine.is_empty() {
            return Err(bad_answer(&format!("the STEP file has no `{name}`")));
        }
        let (min, max) = boxed(mine.iter().flat_map(|b| [b.min, b.max]));
        let volume: f64 = mine.iter().map(|b| b.volume).sum();
        let within = (0..3).all(|k| min[k] >= w.min[k] - BOX_MM && max[k] <= w.max[k] + BOX_MM);
        let same = w.volume.is_none_or(|v| {
            // The box of a turned box is wider than that of what is in it.
            (volume - v).abs() <= VOLUME * v
        });
        if !within || !same {
            return Err(bad_answer(&format!(
                "`{name}` is not in the STEP file as it is in the project"
            )));
        }
        out.push(ExportedSolid {
            size_mm: [0, 1, 2].map(|k| six(max[k] - min[k])),
            min_mm: min.map(six),
            max_mm: max.map(six),
            volume_mm3: six(volume),
            parts: mine.len() as u32,
            ..w.told
        });
    }
    match left.first() {
        Some(b) => Err(bad_answer(&format!(
            "the STEP file has a `{}` nobody asked for",
            b.name
        ))),
        None => Ok(out),
    }
}

/// The components to write, and those that have no solid with why.
fn selection(
    model: &EvaluatedModel,
    i: &ExportFileIn,
) -> Result<(Vec<String>, Vec<ExportSkipped>), ApiError> {
    let solid = |c: &EvalComponent| {
        matches!(c.shape, EvalShape::Part(_)) || { !c.cut && exportable(c.component_type()) }
    };
    let find = |id: &str| model.components.iter().find(|c| c.id == id);
    let mut open: Vec<&EvalComponent> = Vec::new();
    if i.components.is_empty() {
        // Of a pod or an alternative, only what flies with this configuration.
        let inactive = rw_mass::inactive_members(model);
        let all = model.components.iter();
        open.extend(all.filter(|c| !c.cut && !inactive.contains(c.id.as_str())));
    }
    for id in &i.components {
        let Some(c) = find(id) else {
            return Err(with_hint(
                err(
                    ApiErrorCode::NotFound,
                    format!("the rocket has no component `{id}`"),
                ),
                "model_get lists the components",
            ));
        };
        if !solid(c) {
            return Err(with_hint(
                err(
                    ApiErrorCode::InvalidInput,
                    format!("`{id}` has no solid of its own to export"),
                ),
                "leave it out; include_children takes what has a solid and says what it left out",
            ));
        }
        open.push(c);
        if i.include_children {
            open.extend(children_of(model, c));
        }
    }
    let mut seen = BTreeSet::new();
    let (mut ids, mut skipped) = (Vec::new(), Vec::new());
    for c in open {
        if !seen.insert(c.id.as_str()) {
            continue;
        }
        match solid(c) {
            true => ids.push(c.id.clone()),
            false => skipped.push(ExportSkipped {
                id: c.id.clone(),
                reason: "It has no solid of its own.".to_owned(),
            }),
        }
    }
    if ids.is_empty() {
        return Err(with_hint(
            err(ApiErrorCode::InvalidInput, "there is no solid to export"),
            "the rocket has no component with a solid yet",
        ));
    }
    Ok((ids, skipped))
}

/// Refuses what does not go with an assembly; the options it is made with.
fn gate(i: &ExportFileIn) -> Result<ExportOptionsUsed, ApiError> {
    let wrong = |message: String, hint: &str| {
        Err(with_hint(err(ApiErrorCode::InvalidInput, message), hint))
    };
    if i.format != ExportFormat::Step {
        return wrong(
            format!("an assembly is one STEP file, not {}", i.format.name()),
            "use format step; without components, stl and 3mf hold the whole rocket too",
        );
    }
    let refused = (i.part_options().into_iter()).find(|o| match *o {
        "assembly" | "components" | "tab_slots" | "slot_clearance" => false,
        "include_children" => i.components.is_empty(),
        "instances" => i.instances != Some(ExportInstances::All),
        "placement" => i.placement != Some(ExportPlacement::Design),
        _ => true,
    });
    if let Some(o) = refused {
        return wrong(
            format!("`{o}` does not go with `assembly`"),
            match o {
                "part" => {
                    "name the component that places the part in `components`, or leave \
                     `assembly` out to export the part by itself"
                }
                "include_children" => {
                    "it needs `components`; without them the whole rocket is exported"
                }
                _ => {
                    "an assembly has every copy of each component where the rocket has it, with \
                     exact surfaces; leave the option out"
                }
            },
        );
    }
    let d = ExportOptions::default();
    let clearance = export_parts::optional_length(i.slot_clearance.as_ref(), "slot_clearance")?;
    let clearance = six(clearance.unwrap_or(0.0) * 1000.0);
    if !(0.0..=2.0).contains(&clearance) {
        return wrong(
            format!("`slot_clearance` is {clearance} mm; it must be between 0 mm and 2 mm"),
            "0.2 mm is a loose fit on most printers",
        );
    }
    Ok(ExportOptionsUsed {
        placement: ExportPlacement::Design,
        tolerance_mm: 0.0,
        tab_slots: i.tab_slots.unwrap_or(true),
        slot_clearance_mm: clearance,
        instances: ExportInstances::All,
        merge: false,
        include_children: i.include_children,
        min_wall_mm: d.min_wall_mm,
        bed_mm: d.bed_mm,
        assembly: true,
    })
}
