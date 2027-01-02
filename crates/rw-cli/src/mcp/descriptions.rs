//! MCP tool descriptions (R7.3, M1.31): when to use each tool, and for
//! mutating tools the `CheckDelta` shape every one of them returns (I6).
//! The one-line summaries in `rw_api::COMMANDS` stay the schema docs; these
//! longer texts are what an agent reads in `tools/list`.
//!
//! Sibling tools are named bare and prefix-neutral ("the design_check
//! tool"): hosts may list them prefixed (Lecturn: `rw_design_check`) while
//! passing these texts through unchanged, so a text never says the bare name
//! is the exact callable one.

use rw_api::CommandDef;

/// The `CheckDelta` every mutating tool returns, as agents see it.
pub const CHECK_DELTA_SHAPE: &str = "Returns {step, model_hash, dry_run, files: [{path, status: A|M|D}], \
delta: {status: clean|warnings|errors, model_hash, step?, changed: {\"<metric path>\": [before, after]} \
(e.g. \"stability.liftoff\": [1.42, 1.87], SI units; metric paths as in rw://schema/check-report), \
new_diagnostics: [{code, severity, path, message, hint}], resolved_diagnostics: [\"<code>@<path>\"]}}. \
Read delta.status and new_diagnostics before claiming success. dry_run: true previews the delta and writes nothing.";

/// When-to-use text per MCP tool.
fn when(name: &str) -> &'static str {
    match name {
        "project_create" => {
            "Create a new project from a template (empty, minimum, sample, simple-rocket) in an empty project directory. \
             Use once, before any edit; an existing project answers conflict. display_units sets the new \
             project's [display_units] (length = \"cm\"), so no follow-up edit is needed."
        }
        "project_rename" => {
            "Change the project's display name, in rocketwright.toml and rocket.rw.toml as one step. \
             The folder and every id stay the same. The name is part of the model hash, so existing \
             runs read as outdated afterwards."
        }
        "project_validate" => {
            "Schema-only validation of the project files (parse, units, unknown keys), without evaluating \
             physics. Use after editing files directly, or when the design_check tool reports parse errors."
        }
        "model_get" => {
            "Read the evaluated model (SI values, resolved expressions, component stations) or one subtree \
             by JSON pointer (path: /components/3). Use before editing to learn ids, anchors, and current \
             values; version reads a past step (step:<n>, rev:<NN>)."
        }
        "model_patch" => {
            "Edit the model with RFC 6902 ops on id paths (/c/<id>/<field>, /params/<name>/value, \
             /configs/<id>/...). Values with units are strings (\"30 mm\"). The main editing tool: use it \
             for any field change, several ops at once for one logical edit."
        }
        "component_add" => {
            "Add a new component under a fresh id, attached to a named anchor of an existing component \
             (attach.to = \"<id>.<anchor>\"). Use for new parts; edit existing ones with the model_patch tool."
        }
        "component_remove" => {
            "Remove a component; list more in `also` to remove them in the same step (one undo). \
             Components attached to them must be removed too (recursive: true) or re-attached \
             first."
        }
        "design_check" => {
            "The full check report: diagnostics with hints, dims (length in calibers and fineness \
             included), mass breakdown (mass.components[]: component, mass, cg), aero terms \
             (aero.terms[]: component, cna, cp, model), CG/CP, stability at liftoff and burnout, motor fit, clearances, \
             assertions. Run it after every edit and before claiming a design works. set: what-if \
             overrides (rw set paths), nothing written. sim: \"quick\" adds a flight summary of the \
             checked model (overrides included) and sim-based assertions; strict: true treats warnings \
             as failures. part: the id of a custom part, for a short report on that part alone while \
             you work on it: its own problems and, when it is placed, its mass and place and the \
             checks that involve it. What is wrong elsewhere is counted, not listed. With custom \
             parts in the rocket it waits for the CAD worker, a minute or more the first time, and solids \
             in the report holds, in meters: meetings (what overlaps, with its volume in m^3, or touches), \
             fits (clearance: the least room from a part to any wall around it, over its whole length; \
             wall: what that is to, its tube or a coupler, shoulder, ring or other part in it), walls (the thinnest one of each \
             printed part, and its size) and openings (what lies within 5 mm of each end of a hole). \
             openings: holes of part to look at besides those marked keep_clear, each by the id of its \
             feature. The limits are the [cad] table of rocketwright.toml: clearance, interference, \
             min_wall, bed."
        }
        "render" => {
            "Render a view to renders/<config>.<view>.png and return it as an image: the 2D drawings \
             (profile, fin, stations, anchors) with CG/CP markers, or a headless 3D view (iso, top, side, \
             front, rear) with flat check materials (needs rocketwright-render; exits with an I/O error \
             and a hint when absent). With a custom part in the rocket, or any of these, the engine \
             draws the 3D view itself, with no app and in the parts' own colors, and each picture has its \
             own file: camera looks from any direction (from, up) or closer (center_mm, height_mm), in \
             x aft from the nose tip and z up; section cuts the rocket open with a plane \
             ({\"normal\": [0, -1, 0]}, through_mm) and fills the cut faces; isolate draws only the \
             components named, hide leaves them out, clear lets one see through them; look: \"night\" is \
             the rocket in the dark, lit by its parts that have an emission. taken_from in the \
             result can be changed and given as camera; notes says what is not drawn as it is. \
             None of this changes what the person sees; to show them something, use the \
             viewport_show tool. compare=<version> draws what changed since it (removed red, \
             changed amber, added green). Use for visual confirmation of an edit; in the app, \
             the viewport_render tool shows the live viewport."
        }
        "library_search" => {
            "Search the project library (lib/components, lib/materials, lib/motors, lib/fonts) and the built-in \
             parts presets (openrocket-database catalogs) by text and kind. Use to find a part or \
             material ref before adding or editing a component. Without a limit, at most 100 \
             presets are listed."
        }
        "motor_search" => {
            "Search motors (generic curves and lib/motors) by text, impulse class, diameter (\"18 mm\"), \
             and impulse range. Use to pick a motor ref (generic:RW_C6G, lib:<path>#<designation>) for a \
             configuration's mount."
        }
        "motor_show" => {
            "One motor by ref (generic:RW_C6G, lib:<path>#<designation>, or a designation): its \
             specs and the full thrust curve. Use after the motor_search tool, before mounting a motor \
             whose curve or propellant mass matters."
        }
        "simulate" => {
            "Fly a simulation (sims/<id>.rw.toml). Returns at once: a cache hit (status complete, summary) \
             when the inputs are unchanged, otherwise a job_id. Poll the job_status tool or subscribe to \
             rw://jobs/<id>; the run lands in runs/<sim>/<run_id>/ (manifest, summary, events, series). \
             force: true re-runs a cached run."
        }
        "job_status" => {
            "Poll a job started by the simulate tool: state (queued, running, complete, failed, cancelled), \
             progress 0..1, and the run summary once complete."
        }
        "job_cancel" => "Cancel a queued or running job. Finished jobs are returned unchanged.",
        "run_list" => {
            "List each simulation's latest run with computed status: complete (current model), outdated \
             (the model changed since), running, failed, or not_run, with its summary. Use to decide \
             whether to re-simulate."
        }
        "run_diff" => {
            "Compare two runs (a, b), or a run and an oracle golden (golden: tests/oracle/case1-generic.json) \
             with per-key tolerances (tol: {apogee_m: \"3%\"}; defaults from tolerances.json beside the \
             golden). Setup mismatches (conditions, config, sim, motor digest) are listed and the rows \
             are not scored. Against a golden with a static block, rows mass.cg, aero.cp, aero.cna, and \
             stability.liftoff compare the run's own model (its history step when outdated) with the \
             golden: a, b, delta (a - b) and delta_pct, tol, pass; `notes` say which model they came from. \
             `phases`: time, altitude, and speed of rail exit, burnout, apogee, the last deployment, and \
             landing on both sides in time order (never gated): read where a gap opens from these rows."
        }
        "model_diff" => {
            "Semantic diff of two model versions keyed by component id: added, removed, changed fields. \
             Versions: live, HEAD, step:<n>, rev:<NN>, commit:<sha>."
        }
        "history_list" => {
            "List history steps (one per mutating call or watched save) with origin, thread, title, and \
             metrics, plus named revisions. Filter by thread."
        }
        "history_show" => "One history step and its model diff against the previous step.",
        "history_compare" => {
            "Compare any two versions (step:N, rev:NN, run:<id>, live): the source edits keyed by \
             component id with SI values and units, the components removed/changed/added (marks), and \
             the metrics with units (two runs: their flight summaries first). visual=true also draws \
             the red/amber/green profile. breakdown=true adds per-component rows \
             (mass.components.<id>.mass|cg, aero.terms.<id>.cna|cp): attribute a change to a component \
             only from these rows."
        }
        "history_tag" => {
            "Name a version as a revision (Rev NN) so it can be compared or restored later. Use at \
             milestones the user cares about."
        }
        "history_restore" => {
            "Restore an earlier version as a new step (nothing is lost). Use to undo; dry_run previews \
             the delta. A version without a custom part deletes it, and that needs the user's approval."
        }
        "import_file" => {
            "Import an OpenRocket .ork or a motor file (.eng, .rse) into the project. Needs the user's \
             approval."
        }
        "export_file" => {
            "Export the model or a run (ork, rasp, glb, stl, 3mf, csv) to a path inside the project \
             (e.g. exports/rocket.glb), or chosen parts for fabrication: pass components (ids) with \
             stl, 3mf, step, dxf or svg to get each as a closed solid in mm (options: \
             include_children, merge, instances, placement, tolerance, tab_slots, slot_clearance). \
             Name only parts with a solid: a parachute, streamer, shock cord, mass or cut fails the \
             whole call (children of a named part are skipped with a reason). instances defaults to \
             one: one fin of a set, and the solid's instance_count says how many the set has. With \
             no components, stl and 3mf hold the whole rocket: every part a closed solid in mm where \
             the model puts it, cuts and fin-tab slots applied, parts with no solid listed in \
             skipped; a glb lists its custom parts there, which are not in it. A custom part (the part_list tool) is exported by itself with part (its id) and no \
             components, as stl, 3mf or step, or dxf or svg when it is flat, in the rocket or not. It is \
             written where it was drawn; placement: print lays it on the printer's bed for stl and 3mf \
             and warns when it is larger than bed. assembly: true writes one step \
             file of the components (or of the whole rocket), custom parts among them, each solid named \
             after its component and where the rocket has it: use it to look at how things go together \
             in another CAD program. dry_run computes the export and returns its files, sizes and warnings without \
             writing. Needs the user's approval. To save anywhere else, ask the person to use File > \
             Export parts… for parts, or File > Export for ork, rasp, glb, stl and csv."
        }
        "part_list" => {
            "List the custom parts of the project (parts/<id>.part.toml, solids made of features such as \
             extrude, hole and fillet) with the state, revision, size and volume of each, and which parts \
             are made with which. bodies lists the STEP files that parts can be made with (the \
             part_import_body tool brings one in). Reads only; nothing is built."
        }
        "part_get" => {
            "Read one custom part: its parameters with the values they come to, its features in order \
             with how each came out (for one that failed, why and what would mend it; for a sketch, \
             frame has where its axes are on the part), its bodies with volume and box, and its revision. Read it before editing it and pass revision to the \
             part_edit tool as if_revision. feature limits it to one feature. outline: true is the short form: \
             instead of all that each feature holds, values lists the sizes that can be changed, by \
             the names the part_edit tool takes. Lengths are mm, angles degrees."
        }
        "part_names" => {
            "List what can be named on a custom part: faces, edges, corners (vertex), bodies, sketch \
             profiles and mate frames, each with its lasting name, a label in words, its type, its area \
             or length and a point on it. Filter by kind, by the feature that made it, by body or by \
             text in the label. Use it to pick the edge for a fillet or the face for a sketch. A name \
             with exact: false can be measured and not referred to. Pages: pass next_offset as offset."
        }
        "part_edit" => {
            "Make or change a custom part with an ordered list of ops, all or none: create_part, \
             set_param, add_feature, change_feature, move_feature, suppress_feature, delete_feature, \
             rename_feature, edit_sketch, sketch_tool (draws shapes, brings in a DXF or SVG, trims, rounds and repeats curves), \
             set_appearance and others; the part_help tool has the fields \
             and an example of each op and each kind of feature. Put all the ops of one change in one \
             call: later ops can use what earlier ones made, by the names you gave. Name a feature by \
             its name or id; a face, edge, corner or body by {\"face\": \"<name or label>\"} or by a \
             point on it, {\"face\": [x, y, z]} in mm. set_param with a name \
             the part does not have is refused unless the same call uses it, or the op says add: true. \
             State what you expect in expect (bodies, \
             volume_mm3, size_mm, features) and the call is refused when it is not so. A refused call \
             is a normal result: applied is false, nothing is written, and refused says why, with a \
             hint and candidates. So is one that would leave a feature in error, unless allow_errors \
             is true. The result lists the features and bodies that changed, before and after; read \
             summary first, it says when the number of bodies changed. After a write it also has a \
             small picture: the part cut open where the edit changed it, the change in teal; the \
             part_render tool takes visual.section and visual.camera for a larger one. A part does not have to be in \
             the rocket. Deleting the part, or more than half of its features in one call, needs the \
             user's approval. draft_open true: a person has this part open with changes that are not \
             saved; summary says so. Tell the user what you changed."
        }
        "part_measure" => {
            "Measure a custom part: with a and b, the shortest distance and the angle between two \
             things (two bodies: their clearance); with a alone, its radius, length or area; with \
             neither, the volume, surface, centre and box of the whole part. Of a round face or edge \
             (a hole, a peg, a rim) round has where its axis is, the way it runs and the diameter, \
             other_round the same of b, and axes the distance from axis to axis: that is how far two \
             holes are apart, while distance_mm is from wall to wall. A hole square to a flat face has \
             an angle of 90 to it. a and b are references as in the part_edit tool. density_kg_m3 adds the mass. It measures one part by itself, not \
             the rocket: for that use the design_check tool."
        }
        "part_render" => {
            "Look at a custom part: draws it to an image, which is returned, in the rocket or not. Use it \
             after an edit that the numbers do not settle, and before calling a part done. view is iso \
             (default), top, bottom, side, front or rear, in the part's own axes. camera looks from any \
             direction (from, up) or closer (center_mm, height_mm); the camera that comes back can be \
             changed and given again. section cuts it open with a plane ({\"normal\": [0, -1, 0]} takes \
             the half toward -y away) and fills the cut faces. For a part of several bodies: isolate \
             draws only those named, hide leaves them out, clear lets one see through them. It does not \
             use or change the person's window (the viewport_show tool shows a part to them). \
             look: \"night\" draws the part in the dark, lit by its own emission. notes says when a \
             box stands in for a part that could not be built."
        }
        "part_place" => {
            "Put a custom part into the rocket, or put one that is there elsewhere: a custom part \
             counts in the rocket's mass, checks and pictures only once it is placed. attach says which \
             tube it is in and where along it ({\"to\": \"payload_tube.mid\", \"at\": \"mid\"}); the \
             part's x axis then lies on the tube's axis. For any other place add mount: it joins frame \
             (the id of a mate frame of the part, which the part_names tool lists, or fore, mid, aft, \
             axis) to on (\"<component>.<frame>\", with bore and outer for a tube's walls), then \
             offset, turn and flip. params gives this one its own sizes, as numbers with units or \
             expressions over the rocket (\"= parent.length - 20 mm\"). material, or mass, says what it \
             weighs. instances puts several of it round the axis. With an id that is there, what is \
             given replaces what the component has. The result says from where to where it reaches in \
             sits; look with the render tool, and check with the design_check tool. dry_run with solids: \
             true tries a place and says how the part would fit its tube and what it would run into."
        }
        "part_import_body" => {
            "Take a STEP file made by another program into the project as a body that custom parts can \
             be made with, such as a battery to cut a pocket for. path is the file; id is what features \
             call it (the file's name without it). The file is copied to lib/bodies/<id>.step, so the \
             original can go. The result says how many solids it holds, their volume in volume_mm3, the \
             box around them in min_mm and max_mm in the file's own axes, and what surfaces they have; \
             those stay exact. Check the size against what the user said, in case the file has the wrong \
             unit. Then name it in a boolean feature of the part_edit tool, \
             {\"tools\": [{\"part\": \"<id>\"}]}, or have a transform feature place it as a solid of \
             its own, {\"bodies\": [{\"part\": \"<id>\"}]}. dry_run: true only reads it. replace: true puts a new \
             file in the place of one with that id, and the parts in used_by wait until they are built again. A file \
             the CAD worker cannot use is refused with RW-E079 and the reason; tell the user, or draw \
             the shape as a part. Needs the user's approval."
        }
        "part_help" => {
            "How to write a custom part. topics takes the names of kinds of feature and of ops of the \
             part_edit tool, and gives for each one line for every field and an example to put into \
             the part_edit tool. Before the first edit work out which kinds the part needs and ask for \
             all of them in one call, {\"topics\": [\"sketch\", \"extrude\", \"hole\"]}; read each once. \
             The kinds are sketch, extrude, revolve, hole, fillet, chamfer, linear_pattern, \
             circular_pattern, mirror, boolean, shell, sweep, loft, helix, draft, variable_fillet, \
             thicken, offset_face, thread, emboss, split, transform, delete_body, \
             plane, axis, point and mate_frame. topic is for a single one. With neither, a line on \
             each kind, op and other topic. Leave schema out: it adds the same as a long JSON Schema, \
             for programs."
        }
        "schema_get" => {
            "Read a published JSON Schema by name (check-report, tools/model_patch.input, ...), or list \
             the names. Use when unsure of a field or metric path."
        }
        "engine_design" => {
            "Liquid engine sizing and performance from engines/<id>.rw.toml (Isp, c*, throat and exit \
             diameters), listing missing inputs."
        }
        "engine_simulate" => "Tank and feed blowdown simulation of a liquid engine; returns a job.",
        "run_delete" => {
            "Permanently delete one flight or visual run's files from runs/. Name the exact run \
             (<sim>/<run-id> from the run_list tool); a sim id or a shortened id is refused, as is a \
             sim with a job in progress. The model and its history do not change, and flying the same \
             inputs again recreates the run. Needs approval."
        }
        "cfd_import" => {
            "Import a CFD point dataset (CSV: header x,y,z in m, body frame; optional vx,vy,vz and \
             scalar columns; one file per step <prefix>_t<s>.csv, or a directory of them) into \
             runs/cfd.<id>/ with provenance cfd, for page 06 Imported CFD. Display only. Needs approval."
        }
        "thrustcurve_search" => {
            "Search thrustcurve.org for motors by designation or common name (C6, Estes C6), \
             manufacturer, diameter, and impulse class. Network: use only when the user asks for \
             ThrustCurve or for a motor the built-in library lacks. Read only; returns motor ids for \
             the thrustcurve_fetch tool."
        }
        "thrustcurve_fetch" => {
            "Download one motor's data file (.eng or .rse) from thrustcurve.org into lib/motors/, \
             recording its sha256 and source under rocketwright.toml [lib]; returns lib: motor refs to \
             assign. Network; needs the user's approval. Pass a motor id from the thrustcurve_search \
             tool, or a designation that matches one motor."
        }
        _ => "",
    }
}

/// The MCP description of a tool: when to use it, plus the `CheckDelta`
/// shape for mutating tools.
pub fn describe(d: &CommandDef) -> String {
    let w = when(d.name);
    let base = if w.is_empty() { d.summary } else { w };
    let base = base.split_whitespace().collect::<Vec<_>>().join(" ");
    if d.hints.mutating {
        format!("{base} {CHECK_DELTA_SHAPE}")
    } else {
        base
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mcp_tool_has_a_when_to_use_text() {
        for d in rw_api::COMMANDS.iter().filter(|d| d.mcp) {
            assert!(!when(d.name).is_empty(), "{}", d.name);
            let text = describe(d);
            assert_eq!(
                text.contains("delta: {status"),
                d.hints.mutating,
                "{}",
                d.name
            );
            assert!(!text.contains("  "), "{}", d.name);
        }
    }

    /// The kinds are named so that nobody has to ask for the list of them first.
    #[test]
    fn part_help_names_every_kind_of_feature() {
        let list = rw_project::session::part_help(&rw_api::PartHelpIn::default()).unwrap();
        for k in &list.kinds {
            assert!(when("part_help").contains(&k.name), "{}", k.name);
        }
    }

    /// Sibling tools appear only as "the <name> tool" (prefix-neutral);
    /// schema and file paths (`tools/model_patch.input`) do not count.
    #[test]
    fn sibling_tools_are_named_prefix_neutral() {
        let names: Vec<&str> = rw_api::COMMANDS
            .iter()
            .filter(|d| d.mcp)
            .map(|d| d.name)
            .chain(["viewport_render", "viewport_select", "plot_render"])
            .collect();
        let word = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/');
        for d in rw_api::COMMANDS.iter().filter(|d| d.mcp) {
            let text = describe(d);
            for n in names.iter().filter(|n| **n != d.name) {
                for (i, _) in text.match_indices(n) {
                    let before = &text[..i];
                    let after = &text[i + n.len()..];
                    if before.ends_with(word) || after.starts_with(word) {
                        continue;
                    }
                    assert!(
                        before.ends_with("the ") && after.starts_with(" tool"),
                        "{}: names `{n}` bare: …{}…",
                        d.name,
                        &text[i.saturating_sub(20)..(i + n.len() + 10).min(text.len())]
                    );
                }
            }
        }
    }
}
