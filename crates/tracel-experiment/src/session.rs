use std::collections::BTreeMap;
use std::sync::Arc;

use tracel_artifact::bundle::FsBundle;

use crate::{
    ArtifactKind, ExperimentId, MetricDefinition, MetricValue,
    activity::{ActivityEvent, ActivityId},
    error::ExperimentError,
    log::LogRecord,
    reader::ArtifactRef,
};

#[derive(Debug, Clone)]
pub enum Event {
    Args(serde_json::Value),
    Config {
        name: String,
        value: serde_json::Value,
    },
    Log {
        record: LogRecord,
        activity: Option<ActivityId>,
    },
    MetricDefinition {
        name: String,
        definition: MetricDefinition,
    },
    /// Values of metrics at a step.
    Metrics {
        step: u64,
        labels: BTreeMap<String, String>,
        values: Vec<MetricValue>,
        activity: Option<ActivityId>,
    },
    /// Values with no step, of which the last of a series stands.
    Scalars {
        labels: BTreeMap<String, String>,
        values: Vec<MetricValue>,
        activity: Option<ActivityId>,
    },
    ArtifactUsed {
        experiment_id: ExperimentId,
        reference: ArtifactRef,
    },
    Activity(ActivityEvent),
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
    fn record_event(&self, event: Event) -> Result<(), ExperimentError>;

    /// Block until every event recorded so far has left the process.
    fn flush(&self) -> Result<(), ExperimentError> {
        Ok(())
    }

    fn save_artifact(
        &self,
        name: &str,
        kind: ArtifactKind,
        artifact: Box<BundleFn>,
    ) -> Result<(), ExperimentError>;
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
