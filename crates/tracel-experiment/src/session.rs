use std::collections::BTreeMap;
use std::sync::Arc;

use tracel_artifact::bundle::FsBundle;

use crate::{
    ArtifactKind, ExperimentId, MetricDefinition,
    activity::{ActivityEvent, ActivityId},
    error::ExperimentError,
    log::LogRecord,
    reader::ArtifactRef,
};

/// What a run records, as its backend receives it.
#[derive(Debug, Clone)]
pub enum Event {
    /// The input arguments of the run, which replace those before.
    Args(serde_json::Value),
    /// A named configuration.
    Config {
        name: String,
        value: serde_json::Value,
    },
    /// A log record, of an activity or of the run itself.
    Log {
        record: LogRecord,
        activity: Option<ActivityId>,
    },
    /// What a metric is, which replaces what was said of it before.
    MetricDefinition {
        name: String,
        definition: MetricDefinition,
    },
    /// Values of metrics at a step.
    Metrics { step: u64, values: MetricValues },
    /// Values with no step, of which the last of a series stands.
    Scalars(MetricValues),
    /// An artifact the run loaded.
    ArtifactUsed {
        experiment_id: ExperimentId,
        reference: ArtifactRef,
    },
    /// The start, the progress or the end of an activity.
    Activity(ActivityEvent),
}

/// Values of metrics logged together. The name of each, the labels and the activity identify its
/// series.
#[derive(Debug, Clone, PartialEq)]
pub struct MetricValues {
    pub labels: BTreeMap<String, String>,
    pub activity: Option<ActivityId>,
    pub values: Vec<MetricValue>,
}

/// A value of a metric.
#[derive(Debug, Clone, PartialEq)]
pub struct MetricValue {
    pub name: String,
    pub value: f64,
}

/// Final completion state recorded for an experiment run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExperimentCompletion {
    /// The run completed successfully.
    Success,

    /// The run failed with the provided reason.
    Failed(String),
}

pub type BundleFn<'a> = dyn FnOnce(&mut FsBundle) -> Result<(), ExperimentError> + 'a;

/// Session-level implementation for the active experiment run.
pub trait ExperimentSession: Send + Sync {
    /// Records `event`.
    fn record_event(&self, event: Event) -> Result<(), ExperimentError>;

    /// Block until every event recorded so far has left the process.
    fn flush(&self) -> Result<(), ExperimentError> {
        Ok(())
    }

    /// Stores the bundle `artifact` writes, under `name`.
    fn save_artifact(
        &self,
        name: &str,
        kind: ArtifactKind,
        artifact: Box<BundleFn>,
    ) -> Result<(), ExperimentError>;

    /// Records how the run ended. Nothing is recorded after it.
    fn finish(&self, completion: ExperimentCompletion) -> Result<(), ExperimentError>;
}

impl<T> ExperimentSession for Arc<T>
where
    T: ExperimentSession,
{
    fn record_event(&self, event: Event) -> Result<(), ExperimentError> {
        self.as_ref().record_event(event)
    }

    fn flush(&self) -> Result<(), ExperimentError> {
        self.as_ref().flush()
    }

    fn save_artifact(
        &self,
        name: &str,
        kind: ArtifactKind,
        artifact: Box<BundleFn>,
    ) -> Result<(), ExperimentError> {
        self.as_ref().save_artifact(name, kind, artifact)
    }

    fn finish(&self, completion: ExperimentCompletion) -> Result<(), ExperimentError> {
        self.as_ref().finish(completion)
    }
}
