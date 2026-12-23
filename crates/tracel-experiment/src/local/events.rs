use std::collections::BTreeMap;

use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Serialize, Serializer};
use serde_json::{Map, Value};

use crate::session::Event;
use crate::{
    ActivityEvent, ActivityId, ActivitySpec, ActivityStatus, MetricDefinition, MetricGoal,
    MetricValue,
};

/// The file a run appends its events to, one JSON object per line.
pub const EVENTS_FILE: &str = "events.jsonl";

/// One line of `events.jsonl`, with the fields the console's experiment API gives the event.
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Line {
    Attribute {
        key: String,
        value: Value,
    },
    Arguments {
        value: Value,
    },
    Config {
        name: String,
        value: Value,
    },
    Log {
        timestamp: String,
        level: &'static str,
        message: String,
        metadata: Map<String, Value>,
        activity: Option<u64>,
    },
    MetricDefinition {
        name: String,
        description: Option<String>,
        unit: Option<String>,
        goal: Option<&'static str>,
        axis: bool,
    },
    Metrics {
        step: u64,
        #[serde(flatten)]
        values: Values,
    },
    Scalars {
        #[serde(flatten)]
        values: Values,
    },
    InputUsed {
        experiment: String,
        name: String,
        artifact_id: String,
    },
    ActivityStarted {
        timestamp: String,
        activity: ActivitySpec,
    },
    ActivityUpdated {
        timestamp: String,
        id: u64,
        current: u64,
    },
    ActivityMessage {
        timestamp: String,
        id: u64,
        message: String,
    },
    ActivityFinished {
        timestamp: String,
        id: u64,
        status: ActivityStatus,
        message: Option<String>,
    },
}

/// Metric values logged together.
#[derive(Serialize)]
pub struct Values {
    time_ms: i64,
    labels: BTreeMap<String, String>,
    activity: Option<u64>,
    values: Vec<NamedValue>,
}

#[derive(Serialize)]
struct NamedValue {
    name: String,
    #[serde(serialize_with = "non_finite_as_text")]
    value: f64,
}

/// JSON has no number for NaN and the infinities.
fn non_finite_as_text<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    match *value {
        f64::INFINITY => serializer.serialize_str("+inf"),
        f64::NEG_INFINITY => serializer.serialize_str("-inf"),
        value if value.is_nan() => serializer.serialize_str("nan"),
        value => serializer.serialize_f64(value),
    }
}

/// The line `event`, which happens at `now`, is recorded as.
pub fn line(event: Event, now: DateTime<Utc>) -> Line {
    let timestamp = now.to_rfc3339_opts(SecondsFormat::Millis, true);
    let logged = |labels, values: Vec<MetricValue>, activity: Option<ActivityId>| Values {
        time_ms: now.timestamp_millis(),
        labels,
        activity: activity.map(ActivityId::as_u64),
        values: values
            .into_iter()
            .map(|MetricValue { name, value }| NamedValue { name, value })
            .collect(),
    };

    match event {
        Event::Args(value) => Line::Arguments { value },
        Event::Config { name, value } => Line::Config { name, value },
        Event::Log { record, activity } => Line::Log {
            timestamp,
            level: record.level.as_str(),
            message: record.message,
            metadata: record.attributes,
            activity: activity.map(ActivityId::as_u64),
        },
        Event::MetricDefinition {
            name,
            definition:
                MetricDefinition {
                    description,
                    unit,
                    goal,
                    axis,
                },
        } => Line::MetricDefinition {
            name,
            description,
            unit,
            goal: goal.map(|goal| match goal {
                MetricGoal::Minimize => "minimize",
                MetricGoal::Maximize => "maximize",
            }),
            axis,
        },
        Event::Metrics {
            step,
            labels,
            values,
            activity,
        } => Line::Metrics {
            step,
            values: logged(labels, values, activity),
        },
        Event::Scalars {
            labels,
            values,
            activity,
        } => Line::Scalars {
            values: logged(labels, values, activity),
        },
        Event::ArtifactUsed {
            experiment_id,
            reference,
        } => Line::InputUsed {
            experiment: experiment_id.to_string(),
            name: reference.name,
            artifact_id: reference.id,
        },
        Event::Activity(event) => match event {
            ActivityEvent::Started { activity } => Line::ActivityStarted {
                timestamp,
                activity,
            },
            ActivityEvent::Updated { id, current } => Line::ActivityUpdated {
                timestamp,
                id: id.as_u64(),
                current,
            },
            ActivityEvent::Message { id, message } => Line::ActivityMessage {
                timestamp,
                id: id.as_u64(),
                message,
            },
            ActivityEvent::Finished {
                id,
                status,
                message,
            } => Line::ActivityFinished {
                timestamp,
                id: id.as_u64(),
                status,
                message,
            },
        },
    }
}

/// `lines` as JSON Lines: each one JSON object followed by a newline.
pub fn to_jsonl(lines: impl IntoIterator<Item = Line>) -> serde_json::Result<String> {
    let mut jsonl = String::new();
    for line in lines {
        jsonl.push_str(&serde_json::to_string(&line)?);
        jsonl.push('\n');
    }
    Ok(jsonl)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;
    use serde_json::json;

    use super::*;

    #[rstest]
    #[case::finite(0.25, json!(0.25))]
    #[case::not_a_number(f64::NAN, json!("nan"))]
    #[case::infinity(f64::INFINITY, json!("+inf"))]
    #[case::negative_infinity(f64::NEG_INFINITY, json!("-inf"))]
    fn a_value_that_diverged_is_not_lost(#[case] value: f64, #[case] expected: Value) {
        let event = Event::Scalars {
            labels: BTreeMap::new(),
            values: vec![MetricValue {
                name: "loss".to_string(),
                value,
            }],
            activity: None,
        };

        let line = serde_json::to_value(line(event, Utc::now())).unwrap();

        assert_eq!(line["values"][0]["value"], expected);
    }
}
