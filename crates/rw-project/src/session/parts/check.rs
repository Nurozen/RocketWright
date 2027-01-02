//! The design check asked about one custom part: a part in work is checked
//! again and again, and most of a rocket's report says nothing of it.

use std::collections::{BTreeMap, BTreeSet};

use rw_api::{ApiError, PartBuildState, PartFeatureStatus, PartGetIn};
use rw_check::{CheckReport, CheckStatus, CheckedPart};
use rw_model::Severity;
use rw_model::diag::{Diagnostic, E_SET, E_VARIANT};
use rw_model::params::set_pointer;
use rw_part::document::path_of;

use super::Session;

impl Session {
    /// `report` with only what involves the part `id`: what is wrong with its
    /// document, every check of the components that place it, and what is wrong
    /// with the values `set` the caller gave: without them it is another rocket.
    pub(in crate::session) fn check_of_part(
        &self,
        mut report: CheckReport,
        id: &str,
        set: &BTreeMap<String, String>,
    ) -> Result<CheckReport, ApiError> {
        let asked = PartGetIn {
            part: id.to_owned(),
            outline: true,
            ..PartGetIn::default()
        };
        let (state, own, failed) = match self.part_get(&asked) {
            Ok(p) => {
                let failed = p.features.into_iter();
                let failed = failed.filter(|f| f.status == PartFeatureStatus::Failed);
                let failed = failed.map(|f| {
                    let why = f.message.unwrap_or_else(|| "it does not build".to_owned());
                    format!("{}: {why}", f.name)
                });
                (p.state, p.diagnostics, failed.collect::<Vec<_>>())
            }
            // A file that does not parse is what the check is to say.
            Err(e) if !e.diagnostics.is_empty() => {
                (PartBuildState::Unreadable, e.diagnostics, Vec::new())
            }
            Err(e) => return Err(e),
        };
        let placed_by = self.placed_by(id);
        let placed: BTreeSet<&str> = placed_by.iter().map(String::as_str).collect();
        let is = |c: &str| placed.contains(c);
        let file = path_of(id);
        let given: Vec<String> = set.keys().map(|p| set_pointer(p)).collect();
        let of_the_call = |d: &Diagnostic| {
            matches!(&*d.code, E_SET | E_VARIANT)
                || (d.path.as_ref()).is_some_and(|p| given.iter().any(|g| p.starts_with(&**g)))
        };
        let ours = |d: &Diagnostic| {
            let component = (d.path.as_deref())
                .and_then(|p| p.strip_prefix("/c/"))
                .and_then(|p| p.split('/').next());
            of_the_call(d)
                || d.file.as_deref() == Some(&*file)
                || component.is_some_and(is)
                // What two components do to one another is told at one of them.
                || placed.iter().any(|c| d.message.contains(&format!("`{c}`")))
        };
        let (mut kept, others): (Vec<_>, Vec<_>) = report.diagnostics.drain(..).partition(ours);
        for mut d in own {
            d.file.get_or_insert_with(|| file.clone());
            if !kept
                .iter()
                .any(|k| (&k.code, &k.message) == (&d.code, &d.message))
            {
                kept.push(d);
            }
        }
        let of = |ds: &[Diagnostic], s| ds.iter().filter(|d| d.severity == s).count() as u32;
        report.status = match (of(&kept, Severity::Error), of(&kept, Severity::Warning)) {
            (0, 0) if failed.is_empty() => CheckStatus::Clean,
            (0, _) if failed.is_empty() => CheckStatus::Warnings,
            _ => CheckStatus::Errors,
        };
        report.diagnostics = kept;
        report.dims.components.retain(|c| is(&c.component));
        report.mass.components.retain(|c| is(&c.component));
        report.aero.terms.retain(|t| is(&t.component));
        report.motor.clear();
        report.interference.retain(|i| is(&i.a) || is(&i.b));
        (report.clearance).retain(|c| is(&c.a) || c.b.as_deref().is_some_and(is));
        if let Some(s) = &mut report.solids {
            s.meetings
                .retain(|m| is(&m.a.component) || is(&m.b.component));
            s.fits.retain(|f| is(&f.a.component));
            s.openings.retain(|o| is(&o.a.component));
            s.walls.retain(|w| is(&w.component));
        }
        let named = |expr: &str| {
            let mut ids = expr.split("c.").skip(1);
            ids.any(|e| {
                placed
                    .iter()
                    .any(|c| e.strip_prefix(c).is_some_and(|r| r.starts_with('.')))
            })
        };
        report.assertions.retain(|a| named(&a.expr));
        report.report.retain(|expr, _| named(expr));
        report.inputs.retain(|path, _| *path == file);
        report.part = Some(CheckedPart {
            id: id.to_owned(),
            state: (serde_json::to_value(state).ok())
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default(),
            failed,
            placed_by,
            errors_elsewhere: of(&others, Severity::Error),
            warnings_elsewhere: of(&others, Severity::Warning),
        });
        Ok(report)
    }
}
