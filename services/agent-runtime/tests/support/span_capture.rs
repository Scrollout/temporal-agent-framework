//! Test helper: records the `run_id` field of every span a subscriber sees, and the fields of
//! every event (log line) (constitution VII, FR-016). Use on a current-thread test; tests filter
//! by their own run ID.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use tracing::field::{Field, Visit};
use tracing::span::Attributes;
use tracing::{Event, Id, Subscriber};
use tracing_subscriber::layer::{Context, SubscriberExt};
use tracing_subscriber::{Layer, Registry};

/// Fields of one event: field name → value (`message` holds the text).
pub type EventFields = BTreeMap<String, String>;

#[derive(Clone, Default)]
pub struct SpanCapture(Arc<Mutex<Vec<String>>>, Arc<Mutex<Vec<EventFields>>>);

struct Fields(EventFields);

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(field.name().to_owned(), value.to_owned());
    }
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.0.insert(field.name().to_owned(), format!("{value:?}"));
    }
}

struct RunId(Option<String>);

impl Visit for RunId {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "run_id" {
            self.0 = Some(value.to_owned());
        }
    }
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "run_id" {
            self.0 = Some(format!("{value:?}"));
        }
    }
}

impl<S: Subscriber> Layer<S> for SpanCapture {
    fn on_new_span(&self, attrs: &Attributes<'_>, _id: &Id, _ctx: Context<'_, S>) {
        let mut v = RunId(None);
        attrs.record(&mut v);
        if let Some(run_id) = v.0 {
            self.0.lock().unwrap().push(run_id);
        }
    }

    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let mut fields = Fields(EventFields::new());
        event.record(&mut fields);
        self.1.lock().unwrap().push(fields.0);
    }
}

impl SpanCapture {
    /// Installs the capture for the current thread until the guard drops. Rebuilds the callsite
    /// interest cache: parallel tests may have cached "never" for a callsite.
    pub fn install(&self) -> tracing::subscriber::DefaultGuard {
        let guard = tracing::subscriber::set_default(Registry::default().with(self.clone()));
        tracing_core::callsite::rebuild_interest_cache();
        guard
    }

    /// Rebuilds the interest cache again. Call it just before the work under test: a parallel
    /// test that registered a callsite while `install` ran may have cached "never" for it.
    pub fn rearm(&self) {
        tracing_core::callsite::rebuild_interest_cache();
    }

    /// `run_id` values of the spans created so far.
    pub fn run_ids(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }

    /// Fields of the events recorded so far.
    pub fn events(&self) -> Vec<EventFields> {
        self.1.lock().unwrap().clone()
    }
}
