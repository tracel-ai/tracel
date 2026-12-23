//! What a session records, as the messages of the remote experiment protocol.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use tracel_client::MetricGoal as WireMetricGoal;
use tracel_client::websocket::{
    ActivityEventRequest, ActivityMeterRequest, ActivityRequest, ActivityStatusRequest,
    ExperimentCompletion as WireCompletion, ExperimentMessage, InputUsed, LogEntry, LogEntryLevel,
    MetricDefinition, MetricPoints, MetricValues, NamedMetricValue, TimedActivityEvent,
};
use tracel_experiment::session::{Event, ExperimentCompletion};
use tracel_experiment::{
    ActivityEvent, ActivityId, ActivityStatus, LogLevel, LogRecord, MetricGoal, MetricValue,
};

/// The message that reports `event`, which happens at `now`.
pub fn event_message(event: Event, now: DateTime<Utc>) -> ExperimentMessage {
    match event {
        Event::Args(value) => ExperimentMessage::Arguments(value),
        Event::Config { name, value } => ExperimentMessage::Config { name, value },
        Event::Log { record, activity } => {
            ExperimentMessage::LogEntries(vec![to_log_entry(record, activity, now)])
        }
        Event::MetricDefinition { name, definition } => ExperimentMessage::MetricDefinitions {
            definitions: vec![MetricDefinition {
                name,
                description: definition.description,
                unit: definition.unit,
                goal: definition.goal.map(to_wire_goal),
                axis: definition.axis,
            }],
        },
        Event::Metrics {
            step,
            labels,
            values,
            activity,
        } => ExperimentMessage::Metrics {
            records: vec![MetricPoints {
                step,
                values: to_wire_values(labels, values, activity, now),
            }],
        },
        Event::Scalars {
            labels,
            values,
            activity,
        } => ExperimentMessage::Scalars {
            records: vec![to_wire_values(labels, values, activity, now)],
        },
        Event::ArtifactUsed {
            experiment_id: _,
            reference,
        } => ExperimentMessage::InputUsed(InputUsed::Artifact {
            artifact_id: reference.id,
        }),
        Event::Activity(event) => ExperimentMessage::Activity(TimedActivityEvent {
            event: to_wire_activity_event(event),
            timestamp: now.to_rfc3339(),
        }),
    }
}

fn to_log_entry(record: LogRecord, activity: Option<ActivityId>, now: DateTime<Utc>) -> LogEntry {
    LogEntry {
        timestamp: now.to_rfc3339(),
        level: to_wire_log_level(record.level),
        message: record.message,
        metadata: record.attributes,
        activity: activity.map(ActivityId::as_u64),
    }
}

fn to_wire_log_level(level: LogLevel) -> LogEntryLevel {
    match level {
        LogLevel::Trace => LogEntryLevel::Trace,
        LogLevel::Debug => LogEntryLevel::Debug,
        LogLevel::Info => LogEntryLevel::Info,
        LogLevel::Warn => LogEntryLevel::Warn,
        LogLevel::Error => LogEntryLevel::Error,
    }
}

fn to_wire_goal(goal: MetricGoal) -> WireMetricGoal {
    match goal {
        MetricGoal::Minimize => WireMetricGoal::Minimize,
        MetricGoal::Maximize => WireMetricGoal::Maximize,
    }
}

fn to_wire_values(
    labels: BTreeMap<String, String>,
    values: Vec<MetricValue>,
    activity: Option<ActivityId>,
    now: DateTime<Utc>,
) -> MetricValues {
    MetricValues {
        time_ms: now.timestamp_millis(),
        labels,
        activity: activity.map(ActivityId::as_u64),
        values: values
            .into_iter()
            .map(|MetricValue { name, value }| NamedMetricValue { name, value })
            .collect(),
    }
}

fn to_wire_activity_event(event: ActivityEvent) -> ActivityEventRequest {
    match event {
        ActivityEvent::Started { activity: spec } => ActivityEventRequest::Started {
            activity: ActivityRequest {
                id: spec.id.as_u64(),
                parent: spec.parent.map(|parent| parent.as_u64()),
                name: spec.name,
                cancellable: spec.cancellable,
                meter: spec.meter.map(|meter| ActivityMeterRequest {
                    unit: meter.unit,
                    total: meter.total,
                }),
                attributes: spec.attributes,
            },
        },
        ActivityEvent::Updated { id, current } => ActivityEventRequest::Updated {
            id: id.as_u64(),
            current,
        },
        ActivityEvent::Message { id, message } => ActivityEventRequest::Message {
            id: id.as_u64(),
            message,
        },
        ActivityEvent::Finished {
            id,
            status,
            message,
        } => ActivityEventRequest::Finished {
            id: id.as_u64(),
            status: match status {
                ActivityStatus::Success => ActivityStatusRequest::Success,
                ActivityStatus::Abandoned => ActivityStatusRequest::Abandoned,
                ActivityStatus::Failed => ActivityStatusRequest::Failed,
            },
            message,
        },
    }
}

/// The message that reports how a run ended.
pub fn completion_message(completion: ExperimentCompletion) -> ExperimentMessage {
    ExperimentMessage::ExperimentComplete(match completion {
        ExperimentCompletion::Success => WireCompletion::Success,
        ExperimentCompletion::Failed(reason) => WireCompletion::Fail { reason },
    })
}
