//! Logging the metrics of a training loop.

use crate::{ExperimentRunHandle, MetricDefinition};

/// The metric other metrics of a training are charted against by epoch.
pub const EPOCH: &str = "epoch";
/// The label that tells the values of the training, validation and test data apart.
pub const SPLIT: &str = "split";
/// The label of a value computed over several steps, which says over what.
pub const AGGREGATE: &str = "aggregate";
/// The label that tells test sets apart.
pub const TEST_SET: &str = "set";

/// The data a training loop goes over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Split {
    /// The data the model trains on.
    Train,
    /// The data that says how the model does during training.
    Valid,
}

/// Logs the metrics of a training loop, so that every loop's are charted and compared alike.
///
/// The step of a value is how many batches the loop had trained on, and the label [`SPLIT`] says
/// which data it comes from. A loop that has epochs says when each one starts, which makes
/// [`EPOCH`] a metric the others can be charted against.
///
/// ```no_run
/// use tracel_experiment::ExperimentRun;
/// use tracel_experiment::training::{Split, TrainingLogger};
///
/// fn train(run: &ExperimentRun) {
///     let mut training = TrainingLogger::new(run);
///     for epoch in 1..=10 {
///         training.start_epoch(epoch);
///         for batch in 0..100 {
///             let loss = 1.0 / (epoch * 100 + batch) as f64;
///             training.log_batch([("loss", loss)]);
///         }
///         training.log_split(Split::Valid, [("loss", 0.2), ("accuracy", 0.9)]);
///     }
///     training.log_test([("accuracy", 0.88)]);
/// }
/// ```
///
/// Each training has a logger of its own. Those of one run replace each other's values, unless
/// each logs through an activity or under a label of its own, such as the fold of a
/// cross-validation.
pub struct TrainingLogger {
    experiment: ExperimentRunHandle,
    step: u64,
    epoch: Option<u64>,
    is_epoch_new: bool,
}

impl TrainingLogger {
    /// Logs to `experiment`, a run, an activity or a handle of one.
    pub fn new(experiment: impl Into<ExperimentRunHandle>) -> Self {
        Self {
            experiment: experiment.into(),
            step: 0,
            epoch: None,
            is_epoch_new: false,
        }
    }

    /// Continues from `step`, the count of batches a resumed training had already trained on.
    #[must_use]
    pub fn with_step(mut self, step: u64) -> Self {
        self.step = step;
        self
    }

    /// How many batches the loop has trained on: the step to log other metrics at so they line up
    /// with those logged here.
    pub fn step(&self) -> u64 {
        self.step
    }

    /// Says that what is logged from now on belongs to `epoch`.
    ///
    /// An epoch takes at least one step, so that one with no batch logged still has a place of its
    /// own. Starting the current epoch again changes nothing.
    pub fn start_epoch(&mut self, epoch: u64) {
        if self.epoch.is_none() {
            self.experiment
                .define_metric(EPOCH, MetricDefinition::axis());
        }
        if self.epoch.replace(epoch) != Some(epoch) {
            self.is_epoch_new = true;
        }
    }

    /// Logs the values of one training batch, at the next step.
    pub fn log_batch(
        &mut self,
        values: impl IntoIterator<Item = (impl Into<String>, impl Into<f64>)>,
    ) {
        self.advance();
        self.experiment
            .with_label(SPLIT, "train")
            .log_metrics(self.step, values);
    }

    /// Logs values computed over the whole data of `split`, at the current step.
    ///
    /// Those of the training data carry the label [`AGGREGATE`], since the batches have values of
    /// the same names.
    pub fn log_split(
        &mut self,
        split: Split,
        values: impl IntoIterator<Item = (impl Into<String>, impl Into<f64>)>,
    ) {
        if self.is_epoch_new {
            self.advance();
        }
        let labelled = match split {
            Split::Train => self
                .experiment
                .with_label(SPLIT, "train")
                .with_label(AGGREGATE, EPOCH),
            Split::Valid => self.experiment.with_label(SPLIT, "valid"),
        };
        labelled.log_metrics(self.step, values);
    }

    /// Logs the results of a test.
    pub fn log_test(&self, values: impl IntoIterator<Item = (impl Into<String>, impl Into<f64>)>) {
        self.experiment
            .with_label(SPLIT, "test")
            .log_scalars(values);
    }

    /// Logs the results of a test on `set`, one of several test sets.
    pub fn log_test_set(
        &self,
        set: impl Into<String>,
        values: impl IntoIterator<Item = (impl Into<String>, impl Into<f64>)>,
    ) {
        self.experiment
            .with_label(SPLIT, "test")
            .with_label(TEST_SET, set)
            .log_scalars(values);
    }

    fn advance(&mut self) {
        self.step += 1;
        if let Some(epoch) = self.epoch
            && std::mem::take(&mut self.is_epoch_new)
        {
            self.experiment
                .log_metrics(self.step, [(EPOCH, epoch as f64)]);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use rstest::{fixture, rstest};

    use super::*;
    use crate::session::Event;
    use crate::test_support::{MockRun, labels, mock_run};

    struct Training {
        logger: TrainingLogger,
        run: MockRun,
    }

    impl Training {
        fn events(&self) -> Vec<Event> {
            self.run.session.events.lock().unwrap().clone()
        }
    }

    #[fixture]
    fn training(mock_run: MockRun) -> Training {
        Training {
            logger: TrainingLogger::new(&mock_run.run),
            run: mock_run,
        }
    }

    #[rstest]
    fn each_batch_is_a_step_whatever_its_epoch(mut training: Training) {
        training.logger.start_epoch(1);
        training.logger.log_batch([("loss", 0.4)]);
        training.logger.log_batch([("loss", 0.3)]);
        training.logger.start_epoch(2);
        training.logger.log_batch([("loss", 0.2)]);

        assert_eq!(
            training.run.session.series("loss"),
            [(1, 0.4), (2, 0.3), (3, 0.2)]
        );
    }

    #[rstest]
    fn a_resumed_training_continues_from_its_step(training: Training) {
        let mut resumed = training.logger.with_step(200);

        resumed.log_batch([("loss", 0.4)]);

        assert_eq!(training.run.session.series("loss"), [(201, 0.4)]);
    }

    #[rstest]
    fn an_epoch_is_a_point_at_the_step_of_its_first_batch(mut training: Training) {
        training.logger.start_epoch(4);
        training.logger.log_batch([("loss", 0.4)]);
        training.logger.log_batch([("loss", 0.3)]);
        training.logger.start_epoch(5);
        training.logger.log_batch([("loss", 0.2)]);

        assert_eq!(training.run.session.series(EPOCH), [(1, 4.0), (3, 5.0)]);
    }

    #[rstest]
    fn starting_the_current_epoch_again_changes_nothing(mut training: Training) {
        training.logger.start_epoch(1);
        training.logger.log_batch([("loss", 0.4)]);
        training.logger.start_epoch(1);
        training.logger.log_batch([("loss", 0.3)]);

        assert_eq!(training.run.session.series(EPOCH), [(1, 1.0)]);
    }

    #[rstest]
    #[case::the_values_of_the_epoch("accuracy", &[(1, 0.8), (2, 0.9)])]
    #[case::the_epoch_itself(EPOCH, &[(1, 1.0), (2, 2.0)])]
    fn epochs_without_a_batch_do_not_replace_each_other(
        mut training: Training,
        #[case] metric: &str,
        #[case] points: &[(u64, f64)],
    ) {
        training.logger.start_epoch(1);
        training.logger.log_split(Split::Valid, [("accuracy", 0.8)]);
        training.logger.start_epoch(2);
        training.logger.log_split(Split::Valid, [("accuracy", 0.9)]);

        assert_eq!(training.run.session.series(metric), points);
    }

    #[rstest]
    fn other_metrics_can_be_charted_against_the_epoch(mut training: Training) {
        training.logger.start_epoch(1);

        assert!(matches!(
            training.events().as_slice(),
            [Event::MetricDefinition { name, definition }] if name == EPOCH && definition.axis
        ));
    }

    #[rstest]
    #[case::train(Split::Train, labels([(SPLIT, "train"), (AGGREGATE, EPOCH)]))]
    #[case::valid(Split::Valid, labels([(SPLIT, "valid")]))]
    fn the_values_of_a_split_say_which_and_never_mix_with_a_batchs(
        mut training: Training,
        #[case] split: Split,
        #[case] expected: BTreeMap<String, String>,
    ) {
        training.logger.log_split(split, [("loss", 0.35)]);

        assert_eq!(training.run.session.metric_labels(), [expected]);
    }

    #[rstest]
    fn the_values_of_a_split_are_at_the_step_of_the_last_batch(mut training: Training) {
        training.logger.log_batch([("loss", 0.4)]);
        training.logger.log_batch([("loss", 0.3)]);

        training.logger.log_split(Split::Valid, [("accuracy", 0.9)]);

        assert_eq!(training.run.session.series("accuracy"), [(2, 0.9)]);
    }

    #[rstest]
    #[case::the_only_set(
        |training: &TrainingLogger| training.log_test([("accuracy", 0.88)]),
        labels([(SPLIT, "test")])
    )]
    #[case::a_named_set(
        |training: &TrainingLogger| training.log_test_set("rotation", [("accuracy", 0.88)]),
        labels([(SPLIT, "test"), (TEST_SET, "rotation")])
    )]
    fn test_results_are_scalars_of_their_set(
        training: Training,
        #[case] log: fn(&TrainingLogger),
        #[case] expected: BTreeMap<String, String>,
    ) {
        log(&training.logger);

        assert!(matches!(
            training.events().as_slice(),
            [Event::Scalars { labels, .. }] if *labels == expected
        ));
    }
}
