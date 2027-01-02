//! `rw snapshot list|restore`: the copies of the project from before an
//! agent's turns.

use serde_json::{Value, json};

use super::{CmdResult, Opts, Outcome, mutation_outcome};

/// `rw snapshot list`.
pub fn list(opts: &Opts) -> CmdResult {
    let v = opts.call("snapshot_list", json!({}), None)?;
    let mut h: Vec<String> = v["snapshots"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| {
            let after = s["step"].as_u64().map(|n| format!("  after step:{n}"));
            let thread = s["thread"].as_str().map(|t| format!("  thread {t}"));
            format!(
                "{}  {}{}{}",
                s["id"].as_str().unwrap_or("?"),
                s["ts"].as_str().unwrap_or("?"),
                after.unwrap_or_default(),
                thread.unwrap_or_default()
            )
        })
        .collect();
    if h.is_empty() {
        h.push("no copies: one is made before an agent's turn changes the project".into());
    }
    Ok(Outcome::ok(v, h.join("\n")))
}

/// `rw snapshot restore <id> [--dry-run] [--confirm-delete]`.
pub fn restore(opts: &Opts, id: &str, dry_run: bool, confirm_delete: bool) -> CmdResult {
    let mut args = json!({ "id": id });
    for (key, on) in [("dry_run", dry_run), ("confirm_delete", confirm_delete)] {
        if on {
            args[key] = Value::Bool(true);
        }
    }
    let v = opts.call("snapshot_restore", args, None)?;
    Ok(mutation_outcome(opts, v, "", ""))
}
