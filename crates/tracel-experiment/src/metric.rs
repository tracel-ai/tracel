//! What a run's metrics are made of.

/// What a metric is, whatever the labels of its values.
///
/// ```
/// use tracel_experiment::{MetricDefinition, MetricGoal};
///
/// let loss = MetricDefinition::new()
///     .with_description("Cross-entropy of the batch")
///     .with_unit("nats")
///     .with_goal(MetricGoal::Minimize);
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MetricDefinition {
    /// What the metric measures.
    pub description: Option<String>,
    /// The unit of its values.
    pub unit: Option<String>,
    /// Which direction is better, when one is.
    pub goal: Option<MetricGoal>,
    /// Whether other metrics can be charted against this one, such as an epoch.
    pub axis: bool,
}

impl MetricDefinition {
    /// A metric with no description, unit or goal.
    pub fn new() -> Self {
        Self::default()
    }

    /// A metric other metrics can be charted against, such as an epoch.
    pub fn axis() -> Self {
        Self {
            axis: true,
            ..Self::default()
        }
    }

    /// Says what the metric measures.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Gives the unit of the metric's values.
    pub fn with_unit(mut self, unit: impl Into<String>) -> Self {
        self.unit = Some(unit.into());
        self
    }

    /// Says which direction of the metric is better, which is what makes one of its values the
    /// best.
    pub fn with_goal(mut self, goal: MetricGoal) -> Self {
        self.goal = Some(goal);
        self
    }
}

/// Which direction of a metric is better.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetricGoal {
    /// Lower values are better.
    Minimize,
    /// Higher values are better.
    Maximize,
}

/// A value of a metric.
#[derive(Debug, Clone, PartialEq)]
pub struct MetricValue {
    /// Metric name.
    pub name: String,
    /// Metric value.
    pub value: f64,
}

/// Collects `(name, value)` pairs.
pub fn metric_values(
    values: impl IntoIterator<Item = (impl Into<String>, impl Into<f64>)>,
) -> Vec<MetricValue> {
    values
        .into_iter()
        .map(|(name, value)| MetricValue {
            name: name.into(),
            value: value.into(),
        })
        .collect()
}

/// Whether a server stores the values logged with the label `key` = `value`.
pub fn is_stored_label(key: &str, value: &str) -> bool {
    let named = (1..=64).contains(&key.len())
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte));
    let valued = (1..=256).contains(&value.chars().count()) && !value.chars().any(char::is_control);
    named && valued
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::a_word("split", "valid")]
    #[case::every_kind_of_key_character("Data-set_v1.2", "a")]
    #[case::a_value_with_spaces("set", "held out")]
    fn a_label_a_server_stores(#[case] key: &str, #[case] value: &str) {
        assert!(is_stored_label(key, value));
    }

    #[rstest]
    #[case::no_key("", "valid")]
    #[case::a_key_with_a_space("data set", "valid")]
    #[case::a_key_too_long(&"k".repeat(65), "valid")]
    #[case::no_value("split", "")]
    #[case::a_value_of_two_lines("split", "a\nb")]
    #[case::a_value_too_long("split", &"v".repeat(257))]
    fn a_label_a_server_refuses(#[case] key: &str, #[case] value: &str) {
        assert!(!is_stored_label(key, value));
    }
}
