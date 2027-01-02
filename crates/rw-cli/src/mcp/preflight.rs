//! The approval of calls that take away custom parts (R12.1, M6). What such a
//! call deletes shows only against the project, so the session works it out
//! ([`Session::preflight`]) before the call is dispatched, and checks at every
//! attempt that the answer still fits.
//!
//! Lecturn sends the approved call again with the same arguments. The question
//! is kept until then: the approval is for the project the person was asked
//! about, not for the one it finds. Such a call names the request it was
//! approved by. If the question is not here (another process asked it, and has
//! left the project since), what the person saw is not known, and the call has
//! to be made afresh. Under Auto and Full access the first call comes approved,
//! nobody was asked and no request is named; it is held to the project as it
//! is when it comes.
//!
//! [`Session::preflight`]: rw_project::Session::preflight

use std::collections::VecDeque;
use std::sync::Mutex;

use rw_api::Command;
use rw_project::SharedSession;
use rw_project::session::{Preflight, asked_for_something_else};
use serde_json::Value;

use super::approval::Gate;

/// Questions kept for an answer. A question nobody answers stays, so there is
/// an end to how many.
const KEPT: usize = 32;

/// The questions asked and not answered yet.
#[derive(Debug, Default)]
pub struct Questions(Mutex<VecDeque<Preflight>>);

impl Questions {
    /// What to run `cmd` with, for a call with `lecturn/approval` meta
    /// `approval`, or the gate that stops it. `Ok(None)`: the call is none of
    /// these.
    pub fn gate(
        &self,
        session: &SharedSession,
        cmd: &Command,
        approval: &Value,
    ) -> Result<Option<Preflight>, Gate> {
        let now = (session.lock().unwrap_or_else(|e| e.into_inner())).preflight(cmd);
        let Some(now) = now else {
            return Ok(None);
        };
        let mut asked = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if approval["approved"] == Value::Bool(true) {
            let of_call = asked.iter().position(|q| q.same_call(&now));
            if let Some(q) = of_call.and_then(|i| asked.remove(i)) {
                return Ok(Some(q));
            }
            return match approval["requestId"].is_null() {
                true => Ok(Some(now)),
                false => Err(Gate::Refuse(asked_for_something_else())),
            };
        }
        let Some(what) = now.asks.clone() else {
            return Ok(Some(now));
        };
        asked.retain(|q| !q.same_call(&now));
        if asked.len() == KEPT {
            asked.pop_front();
        }
        asked.push_back(now);
        Err(Gate::Ask(what))
    }
}
