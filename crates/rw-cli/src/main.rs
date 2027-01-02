//! `rocketwright` binary entry point (also installed as `rw`). R3.1, M1.30.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use rw_cli::cmd::{self, Opts};

/// Build provenance in the file bytes (`rw_cli::BUILD_PROVENANCE`), read by
/// `cargo xtask audit`; `#[used]` keeps the linker from stripping it.
#[used]
static BUILD_PROVENANCE: [u8; rw_cli::BUILD_PROVENANCE.len()] = rw_cli::provenance_bytes();

#[derive(Parser)]
#[command(
    name = "rocketwright",
    version = rw_cli::VERSION,
    about = "Agent-driven model rocketry CAD and simulation",
    after_help = "Exit codes: 0 clean, 1 failure (check errors, failed diff or sim), 2 usage or I/O."
)]
struct Cli {
    /// Print the tool output as JSON.
    #[arg(long, global = true)]
    json: bool,
    /// Project directory (default: the nearest ancestor with rocketwright.toml).
    #[arg(long, short = 'C', global = true)]
    project: Option<PathBuf>,
    /// Title of the snapshot step this command records when it opens a
    /// project with unrecorded changes (default: `Project opened` for a
    /// project without history, else `External edit`).
    #[arg(long, global = true, value_name = "TITLE")]
    snapshot_label: Option<String>,
    /// Units of the text output: `display` (the project's
    /// `[display_units]`; default mm, g, m/s, m for flight distances, s, deg)
    /// or `si`. `--json` output is always SI and carries a `units` map.
    #[arg(long, global = true, value_name = "si|display", value_parser = ["si", "display"])]
    units: Option<String>,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// Create a project from a template (empty, minimum, sample, simple-rocket).
    Init {
        /// Directory (default: --project or the working directory).
        dir: Option<PathBuf>,
        #[arg(long)]
        template: Option<String>,
        #[arg(long)]
        name: Option<String>,
        /// `[display_units]` of the new project, e.g. `length=cm,mass=kg`.
        #[arg(long, value_name = "KEY=UNIT", value_delimiter = ',')]
        display_units: Vec<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// Canonical formatting of the project files.
    Fmt {
        /// Report only; exit 1 when a file would change.
        #[arg(long)]
        check: bool,
        files: Vec<String>,
    },
    /// Schema-only validation of the project files.
    Validate { files: Vec<String> },
    /// The evaluated model, or one value (`c.fins.span`, `/components/0`).
    Eval {
        path: Option<String>,
        #[arg(long)]
        config: Option<String>,
        #[arg(long)]
        variant: Option<String>,
        /// live, step:<n>, rev:<NN>, commit:<sha>.
        #[arg(long)]
        version: Option<String>,
    },
    /// Set fields: `rw set c.fins.span="30 mm" params.d.value="25 mm"`;
    /// remove them (back to the default): `rw set sims.s.launch_into_wind --unset`.
    Set {
        /// `path=value` (or, with --unset, `path`).
        #[arg(required = true)]
        assignments: Vec<String>,
        /// Remove each path instead of setting it.
        #[arg(long)]
        unset: bool,
        #[arg(long)]
        dry_run: bool,
        /// Step title.
        #[arg(long)]
        label: Option<String>,
    },
    /// Add a component: `rw add <id> '<component JSON>'` (or `@file.json`).
    Add {
        id: String,
        component: String,
        #[arg(long)]
        dry_run: bool,
    },
    /// Remove a component (`rw rm fins`) or a field (`rw rm sims.s.launch_into_wind`).
    Rm {
        /// Component id, or a dotted path / JSON pointer to one field.
        id: String,
        /// Also remove components attached to it.
        #[arg(long)]
        recursive: bool,
        #[arg(long)]
        dry_run: bool,
    },
    /// Re-attach a component: `rw mv <id> <parent>.<anchor> [--at a] [--offset "5 mm"]`.
    Mv {
        id: String,
        to: String,
        #[arg(long)]
        at: Option<String>,
        #[arg(long, allow_hyphen_values = true)]
        offset: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
    /// The design check; exit 1 on errors (or warnings with --strict).
    Check {
        #[arg(long)]
        strict: bool,
        /// `quick`: also fly the configuration's sim.
        #[arg(long)]
        sim: Option<String>,
        #[arg(long)]
        config: Option<String>,
        #[arg(long)]
        variant: Option<String>,
        /// `path=value` overrides (not written).
        #[arg(long = "set")]
        set: Vec<String>,
        /// Only what involves this custom part.
        #[arg(long)]
        part: Option<String>,
        /// A hole of the part to look at from both ends (repeat it): the id of
        /// its feature, or the name of its round face.
        #[arg(long = "opening", requires = "part")]
        openings: Vec<String>,
    },
    /// Render a view to renders/<config>.<view>.png.
    Render {
        /// profile, fin, stations, anchors (3D: iso, top, side, front, rear, exploded, section).
        #[arg(long)]
        view: String,
        #[arg(long)]
        config: Option<String>,
        /// Exact PNG size, `WxH`.
        #[arg(long)]
        imgsize: Option<String>,
        /// 3D: explode factor 0..1.
        #[arg(long)]
        explode: Option<f64>,
        /// 3D: `check` (flat check materials, default) or `pbr`.
        #[arg(long)]
        scheme: Option<String>,
        /// Visual diff against a version (`step:3`, `rev:7`, `run:<id>`):
        /// removed red, changed amber, added green (profile and 3D views).
        #[arg(long)]
        compare: Option<String>,
        #[command(flatten)]
        look: cmd::picture::Look,
    },
    /// Fly a simulation (or reuse its cached run) and print the summary.
    Sim {
        /// The sim's id (`simulation_5`) or display name (`"Simulation 5"`).
        sim: String,
        #[arg(long)]
        config: Option<String>,
        /// Re-run a cached run.
        #[arg(long)]
        force: bool,
    },
    /// Read finished runs: `rw run summary <run> [--fields apogee,max_velocity]`.
    Run {
        #[command(subcommand)]
        what: RunCmd,
    },
    /// Compare models or runs.
    Diff {
        #[command(subcommand)]
        what: DiffCmd,
    },
    /// Project history.
    History {
        #[command(subcommand)]
        what: HistoryCmd,
    },
    /// Copies of the project from before an agent's turns.
    Snapshot {
        #[command(subcommand)]
        what: SnapshotCmd,
    },
    /// Motors (generic curves and lib/motors).
    Motor {
        #[command(subcommand)]
        what: MotorCmd,
    },
    /// Liquid engines (engines/<id>.rw.toml): design and blowdown.
    Engine {
        #[command(subcommand)]
        what: EngineCmd,
    },
    /// Imported CFD point datasets (CSV, spec R6.15).
    Cfd {
        #[command(subcommand)]
        what: CfdCmd,
    },
    /// Custom parts (parts/<id>.part.toml): read, edit and measure them.
    #[command(disable_help_subcommand = true)]
    Part {
        #[command(subcommand)]
        what: PartCmd,
    },
    /// The CAD worker, the program that custom parts need.
    Cad {
        #[command(subcommand)]
        what: CadCmd,
    },
    /// The project library.
    Lib {
        #[command(subcommand)]
        what: LibCmd,
    },
    /// Import a file: `rw import ork <file.ork> [dir]` (replaces the model of
    /// the project, or creates a project in a directory that has none).
    Import {
        #[command(subcommand)]
        what: ImportCmd,
    },
    /// Export: `rw export ork|rasp|glb|stl|3mf|csv <path>` (the whole rocket: STL and 3MF
    /// as closed solids in mm; csv needs --run), or parts for fabrication:
    /// `rw export stl|3mf|step|dxf|svg <path> --component <id>`; a custom part:
    /// `rw export stl|3mf|step|dxf|svg <path> --part <id>`.
    Export {
        format: String,
        /// Output file; a folder (existing, or ending in `/`) when a part
        /// export writes several files. Optional with --dry-run.
        path: Option<String>,
        #[arg(long)]
        config: Option<String>,
        /// Run ref for csv (`<run-id>`, `<sim>/<run-id>`, or a sim id: its latest run).
        #[arg(long)]
        run: Option<String>,
        /// Allow a path outside the project (default: it must stay inside).
        #[arg(long)]
        allow_outside: bool,
        /// Export this component as a part, a closed solid in mm (repeatable).
        #[arg(long = "component", value_name = "ID")]
        components: Vec<String>,
        /// Export this custom part by itself (stl, 3mf, step; dxf and svg when it
        /// is flat), with the values of its document, or those one --component
        /// that places it gives it.
        #[arg(long, value_name = "ID")]
        part: Option<String>,
        /// One STEP file of the components, or of the whole rocket: every solid by
        /// name where the rocket has it, custom parts among them (step only).
        #[arg(long, conflicts_with = "part")]
        assembly: bool,
        /// Also export the parts mounted on and inside each component.
        #[arg(long)]
        children: bool,
        /// Union the selection into one solid, named after the first component.
        #[arg(long)]
        merge: bool,
        /// One instance of a fin set (default), or every instance as its own
        /// solid. A custom part (--part) is one part, written once.
        #[arg(long, value_name = "one|all", value_parser = ["one", "all"])]
        instances: Option<String>,
        /// Of components: on the printer bed (default), or in the rocket's own
        /// frame. A custom part (--part) is where it was drawn (`design`) unless
        /// `print` is given, for stl and 3mf: it then lies on the bed the way it
        /// was drawn.
        #[arg(long, value_name = "print|design", value_parser = ["print", "design"])]
        placement: Option<String>,
        /// Largest gap between a curve and its facets, for all but step (default
        /// 0.01mm; 0.02mm for a custom part, --part).
        #[arg(long, value_name = "LENGTH")]
        tolerance: Option<String>,
        /// Do not cut fin-tab slots into the parent. Not for a custom part
        /// (--part), nor are --slot-clearance and --min-wall.
        #[arg(long)]
        no_tab_slots: bool,
        /// Clearance on each side of a tab slot (default 0).
        #[arg(long, value_name = "LENGTH")]
        slot_clearance: Option<String>,
        /// Warn about walls thinner than this (default 0.8mm).
        #[arg(long, value_name = "LENGTH")]
        min_wall: Option<String>,
        /// Printer bed; warn about solids larger than it in print placement
        /// (default 256mm,256mm,256mm; for a custom part, the project's [cad] bed).
        #[arg(long, value_name = "X,Y,Z")]
        bed: Option<String>,
        /// Compute the export and report it without writing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Published JSON Schemas: list names, or print one.
    Schema { name: Option<String> },
    /// Serve the project (--project <dir>) over MCP on stdio. The first
    /// instance owns the project and serves `.rw/sidecar.sock` (CLI
    /// forwarding); later instances relay their stdio to it (D4).
    Mcp {
        /// Started by the RocketWright app (the app owns the session; R6.1).
        #[arg(long)]
        app: bool,
        /// Do not serve `.rw/sidecar.sock` when owning the project. Later
        /// instances then cannot relay and refuse with RW-E007.
        #[arg(long)]
        no_socket: bool,
        /// Print the `tools/list` result as JSON and exit. Takes no lock and
        /// does not open the project.
        #[arg(long)]
        list_tools: bool,
        /// With `--list-tools`: leave out `project_create`. The app's agent
        /// creates projects with `rw_project_new` instead.
        #[arg(long, requires = "list_tools")]
        hide_project_create: bool,
    },
    /// Run one command by tool name with JSON arguments (forwarded to the
    /// live sidecar when one owns the project; D4). Prints the output JSON.
    Call {
        /// Step title.
        #[arg(long)]
        label: Option<String>,
        /// Command name, e.g. `model_patch`.
        tool: String,
        /// Arguments as a JSON object (default `{}`).
        args: Option<String>,
    },
}

#[derive(Subcommand)]
enum RunCmd {
    /// A run's summary (apogee, max velocity, time to apogee, ...) and its
    /// flight events, in display units. `--fields` with no list prints every
    /// field with its meaning.
    Summary {
        /// Run ref: `<sim>/<run-id>`, `<run-id>`, rw:run/<id>, or a sim id
        /// (its latest run).
        run: Option<String>,
        /// Comma-separated fields to print (`apogee,max_velocity,events`).
        #[arg(long, num_args = 0..=1, value_name = "LIST", long_help = cmd::sim::fields_help())]
        fields: Option<Option<String>>,
    },
}

#[derive(Subcommand)]
enum DiffCmd {
    /// Semantic model diff of two versions (live, step:<n>, rev:<NN>).
    Model { a: String, b: String },
    /// Compare a run with another run or an oracle golden.
    Run {
        a: String,
        b: Option<String>,
        /// Oracle golden JSON (tests/oracle/case1-generic.json).
        #[arg(long)]
        golden: Option<String>,
        /// `key=tol` (`apogee_m=3%`, `time_to_apogee_s=0.3 s`); repeatable.
        #[arg(long)]
        tol: Vec<String>,
    },
}

#[derive(Subcommand)]
enum HistoryCmd {
    Log {
        #[arg(long)]
        thread: Option<String>,
        #[arg(long)]
        limit: Option<u32>,
    },
    Show {
        version: String,
    },
    Tag {
        name: String,
        version: Option<String>,
        /// Revision number (default: one above the highest).
        #[arg(long)]
        number: Option<u32>,
    },
    Compare {
        a: String,
        b: String,
        /// Also draw the compare profile (renders/<config>.profile.compare.png).
        #[arg(long)]
        visual: bool,
        /// Also print each component's mass and CG change and each aero
        /// term's CNa and CP change (which component a change came from).
        #[arg(long)]
        breakdown: bool,
    },
}

#[derive(Subcommand)]
enum SnapshotCmd {
    /// List the copies, the newest first.
    List,
    /// Put the project back as it is in a copy, as one step of the history.
    Restore {
        id: String,
        #[arg(long)]
        dry_run: bool,
        /// Custom parts the copy does not have may be deleted.
        #[arg(long)]
        confirm_delete: bool,
    },
}

#[derive(Subcommand)]
enum ImportCmd {
    /// An OpenRocket .ork (zip, gzip, or XML).
    Ork {
        file: String,
        /// Target directory (default: --project, else the working directory).
        dir: Option<PathBuf>,
        /// `[display_units]` of a project this import creates, e.g. `length=cm,mass=kg`.
        #[arg(long, value_name = "KEY=UNIT", value_delimiter = ',')]
        display_units: Vec<String>,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
enum MotorCmd {
    Search {
        query: Option<String>,
        #[arg(long)]
        class: Option<String>,
        /// e.g. "18 mm".
        #[arg(long)]
        diameter: Option<String>,
        #[arg(long)]
        min_impulse: Option<String>,
        #[arg(long)]
        max_impulse: Option<String>,
        #[arg(long)]
        limit: Option<u32>,
    },
    Show {
        id: String,
    },
    /// Copy a motor file (.eng, .rse) into lib/motors/ and record its sha256.
    Import {
        file: String,
        #[arg(long)]
        dry_run: bool,
    },
    /// Search and download motors from thrustcurve.org (network, on request).
    Thrustcurve {
        #[command(subcommand)]
        what: ThrustcurveCmd,
    },
}

#[derive(Subcommand)]
enum ThrustcurveCmd {
    /// Search thrustcurve.org (needs no project; writes nothing).
    Search {
        /// Designation or common name: C6, H128W, "Estes C6".
        query: Option<String>,
        #[arg(long)]
        manufacturer: Option<String>,
        /// e.g. "18 mm".
        #[arg(long)]
        diameter: Option<String>,
        /// Impulse class letter, e.g. C.
        #[arg(long)]
        impulse_class: Option<String>,
        /// Most motors to list (default 20, at most 100).
        #[arg(long)]
        limit: Option<u32>,
    },
    /// Download a motor's data file into lib/motors/ (like `rw motor import`).
    Fetch {
        /// A ThrustCurve motor id, or a designation matching one motor ("Estes C6-5").
        motor: String,
        #[arg(long)]
        manufacturer: Option<String>,
        /// eng (RASP, default) or rse (RockSim).
        #[arg(long, default_value = "eng")]
        format: String,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
enum EngineCmd {
    /// Size the chamber, nozzle, injector, feed, and tanks (engine_design).
    Design { id: String },
    /// Run the tank blowdown and write runs/engine.<id>/<run>/ (engine_simulate).
    Sim {
        id: String,
        /// Time limit, e.g. "10 s".
        #[arg(long)]
        duration: Option<String>,
    },
}

#[derive(Subcommand)]
enum CfdCmd {
    /// Import a CSV point dataset (one file, or a directory of
    /// <prefix>_t<seconds>.csv steps) into runs/cfd.<id>/<run>/ (cfd_import).
    Import {
        path: String,
        /// Dataset id (default: the file prefix before _t<s>).
        #[arg(long)]
        study: Option<String>,
        #[arg(long)]
        dry_run: bool,
    },
}

#[derive(Subcommand)]
enum PartCmd {
    /// The project's custom parts, and where each stands.
    List,
    /// Build every part that is pending, at its own values and at those the
    /// rocket gives it, and keep what came out. For parts edited by hand or
    /// checked out; an edit and an open project build by themselves.
    Build,
    /// One part: its parameters, its features and how each came out.
    Get {
        part: String,
        /// Only this feature, by id or name.
        #[arg(long)]
        feature: Option<String>,
        /// The short form: each feature's status and the sizes that can be
        /// changed, by the names `rw part edit` takes.
        #[arg(long)]
        outline: bool,
        /// Make its mesh files again if they are gone from this computer.
        #[arg(long)]
        meshes: bool,
    },
    /// What can be named on a part: faces, edges, corners, bodies, profiles
    /// and frames.
    Names {
        part: String,
        #[arg(long, value_name = "face|edge|vertex|body|profile|frame")]
        kind: Option<String>,
        /// Only what this feature made, by id or name.
        #[arg(long)]
        feature: Option<String>,
        /// Only what is on this body.
        #[arg(long)]
        body: Option<String>,
        /// Only labels with this text in them.
        #[arg(long)]
        text: Option<String>,
        #[arg(long)]
        offset: Option<u32>,
        #[arg(long)]
        limit: Option<u32>,
    },
    /// Edit a part with a list of ops, all or none:
    /// `rw part edit <id> '<ops JSON>'` (or `@file.json`, or `-` for stdin).
    /// Exit 1 when the edit is refused.
    Edit {
        part: String,
        ops: String,
        /// Build and report the result without writing it.
        #[arg(long)]
        dry_run: bool,
        /// Only if the part still has this revision (`rw part get`).
        #[arg(long, value_name = "REVISION")]
        if_revision: Option<String>,
        /// What the result has to be, as JSON: `'{"bodies": 1}'`.
        #[arg(long, value_name = "JSON")]
        expect: Option<String>,
        /// Write it even when it leaves a feature in error.
        #[arg(long)]
        allow_errors: bool,
        /// A person agreed to lose the part, or more than half of its features.
        #[arg(long)]
        confirm_delete: bool,
        /// Step title.
        #[arg(long)]
        label: Option<String>,
    },
    /// Measure a part, or something on it: `rw part measure <id> [<what> [<to>]]`,
    /// each as `face=<name or label>` or `edge=<x>,<y>,<z>`.
    Measure {
        part: String,
        a: Option<String>,
        /// Measure the distance and angle to this.
        b: Option<String>,
        /// Density in kg/m^3, for the mass.
        #[arg(long)]
        density: Option<f64>,
    },
    /// Draw a part to a PNG under renders/parts/, in the rocket or not; needs no
    /// app and no window.
    Render {
        part: String,
        /// iso, top, bottom, side, front or rear, in the part's own axes.
        #[arg(long)]
        view: Option<String>,
        #[command(flatten)]
        look: cmd::picture::Look,
        /// PNG size, `WxH`.
        #[arg(long)]
        imgsize: Option<String>,
    },
    /// Put a part into the rocket, or put one that is there elsewhere:
    /// `rw part place sled --to electronics_bay.mid --at mid --material petg`.
    Place(#[command(flatten)] Box<cmd::place::Place>),
    /// Take a STEP file of another program into lib/bodies/, to make parts with:
    /// a boolean feature names it as `{ part = "<id>" }`. Prints what is in it.
    /// Builds nothing: `rw part build` does.
    ImportBody {
        /// The .step or .stp file.
        file: String,
        /// What features call it (default: from the file's name).
        #[arg(long)]
        id: Option<String>,
        /// Put it in the place of another file with this id.
        #[arg(long)]
        replace: bool,
        /// Read the file and write nothing.
        #[arg(long)]
        dry_run: bool,
    },
    /// The kinds of feature and the ops of `rw part edit`; with topics, the
    /// fields and an example of each: `rw part help sketch extrude hole`.
    Help {
        #[arg(value_name = "TOPIC")]
        topics: Vec<String>,
        /// Print the JSON Schema of the kind or op as well
        #[arg(long)]
        schema: bool,
    },
}

#[derive(Subcommand)]
enum CadCmd {
    /// Find the CAD worker, start it and have its kernel build a test cube;
    /// exit 1 when custom parts would not work. Needs no project.
    Doctor,
}

#[derive(Subcommand)]
enum LibCmd {
    Search {
        query: Option<String>,
        /// component, material, preset, motor.
        #[arg(long)]
        kind: Option<String>,
        #[arg(long)]
        limit: Option<u32>,
    },
    Show {
        id: String,
    },
}

fn call(opts: &Opts, label: Option<String>, tool: &str, args: Option<&str>) -> ExitCode {
    let args: serde_json::Value = match serde_json::from_str(args.unwrap_or("{}")) {
        Ok(v) => v,
        Err(e) => return cmd::fail(opts, &cmd::usage(format!("arguments are not JSON: {e}"))),
    };
    let root = match opts.root() {
        Ok(r) => r,
        Err(e) => return cmd::fail(opts, &e),
    };
    match rw_cli::forward::run_with(&root, tool, args, label, opts.snapshot_label.as_deref()) {
        Ok(v) => {
            println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
            ExitCode::SUCCESS
        }
        Err(e) => {
            // `call` always reports errors as JSON (scripts and tests read it).
            let json = Opts {
                json: true,
                ..opts.clone()
            };
            cmd::fail(&json, &e)
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let opts = Opts {
        json: cli.json,
        project: cli.project.clone(),
        snapshot_label: cli.snapshot_label.clone(),
        units: cli
            .units
            .as_deref()
            .and_then(rw_cli::display::UnitsMode::parse)
            .unwrap_or_default(),
    };
    let Some(c) = cli.cmd else {
        println!("{}", rw_cli::version_line());
        return ExitCode::SUCCESS;
    };
    let r = match c {
        Cmd::Mcp {
            app,
            no_socket,
            list_tools,
            hide_project_create,
        } => {
            let Some(project) = opts.project.clone() else {
                return cmd::fail(&opts, &cmd::usage("rocketwright mcp needs --project <dir>"));
            };
            return rw_cli::mcp::main(rw_cli::mcp::McpOptions {
                project,
                app,
                socket: !no_socket,
                list_tools,
                hide_project_create,
            });
        }
        Cmd::Call { label, tool, args } => return call(&opts, label, &tool, args.as_deref()),
        Cmd::Init {
            dir,
            template,
            name,
            display_units,
            dry_run,
        } => cmd::project::init(&opts, dir, template, name, display_units, dry_run),
        Cmd::Fmt { check, files } => cmd::project::fmt(&opts, check, files),
        Cmd::Validate { files } => cmd::project::validate(&opts, files),
        Cmd::Eval {
            path,
            config,
            variant,
            version,
        } => cmd::project::eval(&opts, path, config, variant, version),
        Cmd::Set {
            assignments,
            unset: true,
            dry_run,
            label,
        } => cmd::edit::unset(&opts, &assignments, dry_run, label),
        Cmd::Set {
            assignments,
            unset: false,
            dry_run,
            label,
        } => cmd::edit::set(&opts, &assignments, dry_run, label),
        Cmd::Add {
            id,
            component,
            dry_run,
        } => cmd::edit::add(&opts, &id, &component, dry_run),
        Cmd::Rm {
            id,
            recursive,
            dry_run,
        } => cmd::edit::rm(&opts, &id, recursive, dry_run),
        Cmd::Mv {
            id,
            to,
            at,
            offset,
            dry_run,
        } => cmd::edit::mv(&opts, &id, &to, at, offset, dry_run),
        Cmd::Check {
            strict,
            sim,
            config,
            variant,
            set,
            part,
            openings,
        } => {
            let of = part.as_deref().map(|p| (p, &*openings));
            cmd::check::check(&opts, strict, sim, config, variant, &set, of)
        }
        Cmd::Render {
            view,
            config,
            imgsize,
            explode,
            scheme,
            compare,
            look,
        } => cmd::check::render(
            &opts,
            &view,
            config,
            imgsize,
            cmd::check::Render3d {
                explode,
                scheme,
                compare,
                look,
            },
        ),
        Cmd::Sim { sim, config, force } => cmd::sim::sim(&opts, &sim, config, force),
        Cmd::Run { what } => match what {
            RunCmd::Summary { run, fields } => cmd::sim::run_summary(&opts, run, fields),
        },
        Cmd::Diff { what } => match what {
            DiffCmd::Model { a, b } => cmd::sim::diff_model(&opts, &a, &b),
            DiffCmd::Run { a, b, golden, tol } => cmd::sim::diff_run(&opts, &a, b, golden, &tol),
        },
        Cmd::History { what } => match what {
            HistoryCmd::Log { thread, limit } => cmd::history::log(&opts, thread, limit),
            HistoryCmd::Show { version } => cmd::history::show(&opts, &version),
            HistoryCmd::Tag {
                name,
                version,
                number,
            } => cmd::history::tag(&opts, &name, version, number),
            HistoryCmd::Compare {
                a,
                b,
                visual,
                breakdown,
            } => cmd::history::compare(&opts, &a, &b, visual, breakdown),
        },
        Cmd::Snapshot { what } => match what {
            SnapshotCmd::List => cmd::snapshot::list(&opts),
            SnapshotCmd::Restore {
                id,
                dry_run,
                confirm_delete,
            } => cmd::snapshot::restore(&opts, &id, dry_run, confirm_delete),
        },
        Cmd::Motor { what } => match what {
            MotorCmd::Search {
                query,
                class,
                diameter,
                min_impulse,
                max_impulse,
                limit,
            } => cmd::library::motor_search(
                &opts,
                query,
                class,
                diameter,
                min_impulse,
                max_impulse,
                limit,
            ),
            MotorCmd::Show { id } => cmd::library::motor_show(&opts, &id),
            MotorCmd::Import { file, dry_run } => cmd::motor::import(&opts, &file, dry_run),
            MotorCmd::Thrustcurve { what } => match what {
                ThrustcurveCmd::Search {
                    query,
                    manufacturer,
                    diameter,
                    impulse_class,
                    limit,
                } => cmd::motor::thrustcurve_search(
                    &opts,
                    query,
                    manufacturer,
                    diameter,
                    impulse_class,
                    limit,
                ),
                ThrustcurveCmd::Fetch {
                    motor,
                    manufacturer,
                    format,
                    dry_run,
                } => cmd::motor::thrustcurve_fetch(&opts, &motor, manufacturer, &format, dry_run),
            },
        },
        Cmd::Engine { what } => match what {
            EngineCmd::Design { id } => cmd::engine::design(&opts, &id),
            EngineCmd::Sim { id, duration } => cmd::engine::sim(&opts, &id, duration),
        },
        Cmd::Cfd { what } => match what {
            CfdCmd::Import {
                path,
                study,
                dry_run,
            } => cmd::cfd::import(&opts, &path, study, dry_run),
        },
        Cmd::Part { what } => match what {
            PartCmd::List => cmd::part::list(&opts),
            PartCmd::Build => cmd::part::build(&opts),
            PartCmd::Get {
                part,
                feature,
                outline,
                meshes,
            } => cmd::part::get(&opts, &part, feature, outline, meshes),
            PartCmd::Names {
                part,
                kind,
                feature,
                body,
                text,
                offset,
                limit,
            } => {
                let args = serde_json::json!({
                    "part": part, "kind": kind, "feature": feature, "body": body,
                    "text": text, "offset": offset, "limit": limit,
                });
                cmd::part::names(&opts, args)
            }
            PartCmd::Edit {
                part,
                ops,
                dry_run,
                if_revision,
                expect,
                allow_errors,
                confirm_delete,
                label,
            } => cmd::part::edit(
                &opts,
                cmd::part::EditArgs {
                    part,
                    ops,
                    dry_run,
                    if_revision,
                    expect,
                    allow_errors,
                    confirm_delete,
                    label,
                },
            ),
            PartCmd::Measure {
                part,
                a,
                b,
                density,
            } => cmd::part::measure(&opts, &part, a.as_deref(), b.as_deref(), density),
            PartCmd::Render {
                part,
                view,
                look,
                imgsize,
            } => cmd::part::render(&opts, &part, view, &look, imgsize.as_deref()),
            PartCmd::Place(p) => cmd::place::place(&opts, &p),
            PartCmd::ImportBody {
                file,
                id,
                replace,
                dry_run,
            } => cmd::part::import_body(&opts, &file, id, replace, dry_run),
            PartCmd::Help { topics, schema } => cmd::part::help(topics, schema),
        },
        Cmd::Cad { what } => match what {
            CadCmd::Doctor => cmd::cad::doctor(),
        },
        Cmd::Lib { what } => match what {
            LibCmd::Search { query, kind, limit } => {
                cmd::library::lib_search(&opts, query, kind, limit)
            }
            LibCmd::Show { id } => cmd::library::lib_show(&opts, &id),
        },
        Cmd::Import { what } => match what {
            ImportCmd::Ork {
                file,
                dir,
                display_units,
                dry_run,
            } => cmd::interop::import_ork(&opts, &file, dir, display_units, dry_run),
        },
        Cmd::Export {
            format,
            path,
            config,
            run,
            allow_outside,
            components,
            part,
            assembly,
            children,
            merge,
            instances,
            placement,
            tolerance,
            no_tab_slots,
            slot_clearance,
            min_wall,
            bed,
            dry_run,
        } => cmd::interop::export(
            &opts,
            cmd::interop::ExportArgs {
                format,
                path,
                config,
                run,
                allow_outside,
                components,
                part,
                assembly,
                children,
                merge,
                instances,
                placement,
                tolerance,
                no_tab_slots,
                slot_clearance,
                min_wall,
                bed,
                dry_run,
            },
        ),
        Cmd::Schema { name } => cmd::project::schema(&opts, name),
    };
    cmd::finish(&opts, r)
}
