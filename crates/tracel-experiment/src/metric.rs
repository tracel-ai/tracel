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

    /// Says what the metric measures, in at most 1,000 characters: a server ignores the definition
    /// otherwise.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Gives the unit of the metric's values, in at most 32 characters: a server ignores the
    /// definition otherwise.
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
