//! What the person at the window does, told to whoever listens (an agent host): the document in front, the objects they
//! selected, and the edits they made.
//!
//! Only the person's own actions are told. Whatever a control request changes is taken as already known
//! ([`Watch`], [`VectorcraftApp::as_agent`]), so an agent never hears of its own edits. Nothing is told until it has
//! settled: a marquee drag is one selection, and a run of quick edits is one report.

use std::collections::HashMap;
use std::time::Duration;

use craft::ui::runtime::motion::Instant;
use serde_json::{Value, json};
use vectorcraft_doc::{NodeId, NodeKind};
use vectorcraft_engine::DocState;

use crate::VectorcraftApp;

/// What the person has in front of them changed: the document or what is selected. One report holds all of it, as a
/// listener may keep only the last.
pub const VIEW: &str = "view";
/// The person changed a document.
pub const EDITED: &str = "edited";

/// How long something stays as it is before it is told.
const SETTLED: Duration = Duration::from_millis(600);
/// The most selected objects described in one report; `document.inspect` has the rest.
const MAX_OBJECTS: usize = 20;
/// The most characters of a selected type object told.
const MAX_TEXT: usize = 500;
/// The most edits named in one report.
const MAX_CHANGES: usize = 20;

/// Takes one report: its name ([`VIEW`] or [`EDITED`]) and its details.
pub type Listener = Box<dyn FnMut(&'static str, Value)>;

/// A value the window shows, and what of it has been told.
#[derive(Default)]
struct Followed<T> {
    told: T,
    /// What it is now, and since when, while that hasn't been told.
    now: Option<(T, Instant)>,
}

impl<T: PartialEq + Clone> Followed<T> {
    /// Takes the value as it is. True once a change has settled, which then counts as told.
    fn settled(&mut self, value: T, now: Instant) -> bool {
        if value == self.told {
            self.now = None;
            return false;
        }
        match &self.now {
            Some((seen, since)) if *seen == value => {
                if now.saturating_duration_since(*since) < SETTLED {
                    return false;
                }
                self.told = value;
                self.now = None;
                true
            }
            _ => {
                self.now = Some((value, now));
                false
            }
        }
    }

    /// The value is an agent's doing: nothing to tell.
    fn adopt(&mut self, value: T) {
        self.told = value;
        self.now = None;
    }
}

/// The document in front (its uid) and the selected objects.
type Seen = (Option<u64>, Vec<NodeId>);

/// Where a document's history stands: the step it is at and how many steps lie behind and ahead.
#[derive(Clone, Copy, PartialEq)]
struct At {
    step: (u64, u64),
    undo: usize,
    redo: usize,
}

impl At {
    fn of(st: &DocState) -> Self {
        Self { step: st.history.step(), undo: st.history.undo.len(), redo: st.history.redo.len() }
    }
}

/// Edits of one document not yet told.
struct Pending {
    changes: Vec<String>,
    more: usize,
    since: Instant,
}

/// What the window has told of the person's doings.
#[derive(Default)]
pub(crate) struct Watch {
    listener: Option<Listener>,
    view: Followed<Seen>,
    /// Each document's history as already accounted for.
    edits: HashMap<u64, At>,
    pending: HashMap<u64, Pending>,
    /// A file an agent asked to open or place is still loading: what it brings is the agent's doing too.
    agent_loading: bool,
}

impl VectorcraftApp {
    /// Tells `listener` what the person does from now on.
    pub fn listen_to_person(&mut self, listener: Listener) {
        self.person.listener = Some(listener);
        self.account_for_edits();
        let seen = self.seen();
        self.person.view.adopt(seen);
    }

    /// Runs `act` for an agent: what it changes is no news. What the person did before it is still told.
    pub(crate) fn as_agent<R>(&mut self, act: impl FnOnce(&mut Self) -> R) -> R {
        if self.person.listener.is_none() {
            return act(self);
        }
        self.note_person_edits();
        let before = self.seen();
        let result = act(self);
        let after = self.seen();
        if after != before {
            self.person.view.adopt(after);
        }
        self.account_for_edits();
        self.person.agent_loading |= self.loading();
        result
    }

    fn loading(&self) -> bool {
        !self.opening.pending.is_empty() || !self.placing.pending.is_empty()
    }

    /// The documents as they are now are no news.
    fn account_for_edits(&mut self) {
        self.person.edits = self.session.documents().iter().map(|d| (d.uid, At::of(d))).collect();
    }

    fn seen(&self) -> Seen {
        match self.session.active() {
            Some(st) => (Some(st.uid), st.selection.objects.clone()),
            None => (None, Vec::new()),
        }
    }

    /// Takes down the edits made since the last look, as the person's.
    fn note_person_edits(&mut self) {
        if self.person.listener.is_none() {
            return;
        }
        let now = Instant::now();
        let docs = self.session.documents();
        self.person.edits.retain(|uid, _| docs.iter().any(|d| d.uid == *uid));
        self.person.pending.retain(|uid, _| docs.iter().any(|d| d.uid == *uid));
        for st in docs {
            let at = At::of(st);
            // A document seen for the first time is as it was opened.
            let Some(old) = self.person.edits.insert(st.uid, at) else { continue };
            if old.step == at.step {
                continue;
            }
            let label = |step: Option<&vectorcraft_engine::HistoryEntry>| step.map(|e| e.label.clone());
            let change = if at.undo < old.undo && at.redo > old.redo {
                label(st.history.redo.last()).map(|l| format!("Undid: {l}"))
            } else if at.undo > old.undo && at.redo < old.redo && at.undo + at.redo == old.undo + old.redo {
                label(st.history.undo.last()).map(|l| format!("Redid: {l}"))
            } else if at.step.0 != old.step.0 {
                label(st.history.undo.last())
            } else {
                None
            };
            let Some(change) = change else { continue };
            let pending = self.person.pending.entry(st.uid).or_insert_with(|| Pending { changes: Vec::new(), more: 0, since: now });
            pending.since = now;
            // A scrubbed field or a held arrow key is one change, however many steps it merges.
            if old.undo == at.undo && pending.changes.last() == Some(&change) {
                continue;
            }
            if pending.changes.len() < MAX_CHANGES {
                pending.changes.push(change);
            } else {
                pending.more = pending.more.saturating_add(1);
            }
        }
    }

    /// Each pass: tells what the person did, once it has settled.
    pub(crate) fn tell_person(&mut self, ctx: &egui::Context) {
        if self.person.listener.is_none() {
            return;
        }
        if self.person.agent_loading {
            self.account_for_edits();
            let seen = self.seen();
            self.person.view.adopt(seen);
            self.person.agent_loading = self.loading();
            return;
        }
        let now = Instant::now();
        let mut reports: Vec<(&'static str, Value)> = Vec::new();
        self.note_person_edits();
        let settled: Vec<u64> =
            self.person.pending.iter().filter(|(_, p)| now.saturating_duration_since(p.since) >= SETTLED).map(|(uid, _)| *uid).collect();
        for uid in settled {
            if let (Some(p), Some(st)) = (self.person.pending.remove(&uid), self.session.documents().iter().find(|d| d.uid == uid)) {
                let mut report = json!({ "document": st.title(), "changes": p.changes, "unsaved": st.is_dirty() });
                if p.more > 0 {
                    report["moreChanges"] = json!(p.more);
                }
                reports.push((EDITED, report));
            }
        }
        // A drag still under way hasn't selected anything yet.
        if !ctx.input(|i| i.pointer.any_down()) && self.person.view.settled(self.seen(), now) {
            reports.push((VIEW, self.view_report()));
        }
        if !self.person.pending.is_empty() || self.person.view.now.is_some() {
            ctx.request_repaint_after(SETTLED / 2);
        }
        if let Some(listener) = self.person.listener.as_mut() {
            for (name, report) in reports {
                listener(name, report);
            }
        }
    }

    /// The document in front and what is selected in it.
    fn view_report(&self) -> Value {
        let Some(st) = self.session.active() else { return json!({ "document": null }) };
        let selected: Vec<Value> = st
            .selection
            .objects
            .iter()
            .take(MAX_OBJECTS)
            .filter_map(|id| {
                let node = st.doc.node(*id)?;
                let mut object = json!({ "id": id.0, "name": node.display_name(), "kind": node.kind_label() });
                if let Some(r) = st.doc.bounds_of(&[*id], false) {
                    object["bounds"] = json!({ "x": r.x0, "y": r.y0, "width": r.width(), "height": r.height() });
                }
                if let NodeKind::Text(text) = &node.kind {
                    object["text"] = json!(text.plain_text().chars().take(MAX_TEXT).collect::<String>());
                }
                Some(object)
            })
            .collect();
        json!({
            "document": st.title(),
            "path": st.path,
            "selected": selected,
            "selectedCount": st.selection.objects.len(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_told_once_after_it_settles_and_never_when_an_agent_made_it() {
        let start = Instant::now();
        let mut value = Followed { told: 1, now: None };
        assert!(!value.settled(2, start));
        assert!(!value.settled(3, start + SETTLED), "still moving");
        assert!(value.settled(3, start + SETTLED * 2));
        assert!(!value.settled(3, start + SETTLED * 4), "told already");
        value.adopt(7);
        assert!(!value.settled(7, start + SETTLED * 8));
    }
}
