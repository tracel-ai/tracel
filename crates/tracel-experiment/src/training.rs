//! Recording the metrics of a training loop.

use std::collections::HashMap;

use crate::{ExperimentRunHandle, MetricDefinition};

/// The metric other metrics of a training are charted against by epoch.
pub const EPOCH: &str = "epoch";
/// The label that tells the values of the training, validation and test data apart.
pub const SPLIT: &str = "split";
/// The label of a value computed over several steps, which says over what.
pub const AGGREGATE: &str = "agg";
/// The label that tells test sets apart.
pub const TEST_SET: &str = "set";

/// The data an epoch goes over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Split {
    /// The data the model trains on.
    Train,
    /// The data that says how the model does during training.
    Valid,
}

/// Records the metrics of a training loop, so that every loop's are charted and compared alike.
///
/// The step of a value is how many batches the loop had trained on. [`EPOCH`] is a metric the
/// others can be charted against, and the label [`SPLIT`] says which data a value comes from.
///
/// ```no_run
/// use tracel_experiment::ExperimentRun;
/// use tracel_experiment::training::{Split, TrainingRecorder};
///
/// fn train(run: &ExperimentRun) {
///     let mut recorder = TrainingRecorder::new(run);
///     for epoch in 1..=10 {
///         for batch in 0..100 {
///             let loss = 1.0 / (epoch * 100 + batch) as f64;
///             recorder.record_batch(epoch, [("loss", loss)]);
///         }
///         recorder.record_epoch(epoch, Split::Valid, [("loss", 0.2), ("accuracy", 0.9)]);
///     }
///     recorder.record_test(None, [("accuracy", 0.88)]);
/// }
/// ```
pub struct TrainingRecorder {
    experiment: ExperimentRunHandle,
    step: u64,
    epoch: Option<usize>,
    epoch_values: HashMap<EpochValue, f64>,
}

#[derive(PartialEq, Eq, Hash)]
struct EpochValue {
    metric: String,
    epoch: usize,
    split: Split,
}

impl TrainingRecorder {
    /// Records to `experiment`, a run, an activity or a handle of one.
    pub fn new(experiment: impl Into<ExperimentRunHandle>) -> Self {
        Self {
            experiment: experiment.into(),
            step: 0,
            epoch: None,
            epoch_values: HashMap::new(),
        }
    }

    /// How many batches the loop has trained on: the step to log other metrics at so they line up
    /// with those recorded here.
    pub fn step(&self) -> u64 {
        self.step
    }

    /// Records the values of one training batch of `epoch`, at the next step.
    pub fn record_batch(
        &mut self,
        epoch: usize,
        values: impl IntoIterator<Item = (impl Into<String>, impl Into<f64>)>,
    ) {
        self.step += 1;
        if self.epoch.replace(epoch) != Some(epoch) {
            self.experiment
                .define_metric(EPOCH, MetricDefinition::axis());
            self.experiment
                .log_metrics(self.step, [(EPOCH, epoch as f64)]);
        }
        self.experiment
            .with_label(SPLIT, "train")
            .log_metrics(self.step, values);
    }

    /// Records the values of the whole of `epoch` over the data of `split`, at the current step.
    ///
    /// Those of the training data carry the label [`AGGREGATE`], since the batches have values of
    /// the same names.
    pub fn record_epoch(
        &mut self,
        epoch: usize,
        split: Split,
        values: impl IntoIterator<Item = (impl Into<String>, impl Into<f64>)>,
    ) {
        let values: Vec<(String, f64)> = values
            .into_iter()
            .map(|(name, value)| (name.into(), value.into()))
            .collect();
        for (metric, value) in &values {
            let metric = metric.clone();
            self.epoch_values.insert(
                EpochValue {
                    metric,
                    epoch,
                    split,
                },
                *value,
            );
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

    /// Records the results of a test, on the test set named `set` when there are several.
    pub fn record_test(
        &mut self,
        set: Option<&str>,
        values: impl IntoIterator<Item = (impl Into<String>, impl Into<f64>)>,
    ) {
        let test = self.experiment.with_label(SPLIT, "test");
        let test = match set {
            Some(set) => test.with_label(TEST_SET, set),
            None => test,
        };
        test.log_scalars(values);
    }

    /// The value [`record_epoch`](Self::record_epoch) recorded of `metric` for `epoch` and
    /// `split`, to decide with it whether to stop or which checkpoint is the best.
    pub fn epoch_value(&self, metric: &str, epoch: usize, split: Split) -> Option<f64> {
        let key = EpochValue {
            metric: metric.to_string(),
            epoch,
            split,
        };
        self.epoch_values.get(&key).copied()
    }
}

#[cfg(test)]
mod tests {
    use rstest::{fixture, rstest};

    use super::*;
    use crate::session::Event;
    use crate::test_support::{MockRun, labels, mock_run};

    struct Training {
        recorder: TrainingRecorder,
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
            recorder: TrainingRecorder::new(&mock_run.run),
            run: mock_run,
        }
    }

    #[rstest]
    fn each_batch_is_a_step_whatever_its_epoch(mut training: Training) {
        training.recorder.record_batch(1, [("loss", 0.4)]);
        training.recorder.record_batch(1, [("loss", 0.3)]);
        training.recorder.record_batch(2, [("loss", 0.2)]);

        assert_eq!(
            training.run.session.series("loss"),
            [(1, 0.4), (2, 0.3), (3, 0.2)]
        );
    }

    #[rstest]
    fn an_epoch_is_a_point_at_the_step_of_its_first_batch(mut training: Training) {
        training.recorder.record_batch(4, [("loss", 0.4)]);
        training.recorder.record_batch(4, [("loss", 0.3)]);
        training.recorder.record_batch(5, [("loss", 0.2)]);

        assert_eq!(training.run.session.series(EPOCH), [(1, 4.0), (3, 5.0)]);
    }

    #[rstest]
    fn other_metrics_can_be_charted_against_the_epoch(mut training: Training) {
        training.recorder.record_batch(1, [("loss", 0.4)]);

        assert!(matches!(
            training.events().first(),
            Some(Event::MetricDefinition { name, definition })
                if name == EPOCH && definition.axis
        ));
    }

    #[rstest]
    #[case::train(Split::Train, &[(SPLIT, "train"), (AGGREGATE, EPOCH)])]
    #[case::valid(Split::Valid, &[(SPLIT, "valid")])]
    fn the_values_of_an_epoch_say_their_split_and_never_mix_with_a_batchs(
        mut training: Training,
        #[case] split: Split,
        #[case] expected: &[(&str, &str)],
    ) {
        training.recorder.record_epoch(1, split, [("loss", 0.35)]);

        let expected = expected
            .iter()
            .map(|(key, value)| (key.to_string(), value.to_string()))
            .collect();
        assert_eq!(training.run.session.metric_labels(), [expected]);
    }

    #[rstest]
    fn the_values_of_an_epoch_are_at_the_step_of_its_last_batch(mut training: Training) {
        training.recorder.record_batch(1, [("loss", 0.4)]);
        training.recorder.record_batch(1, [("loss", 0.3)]);

        training
            .recorder
            .record_epoch(1, Split::Valid, [("accuracy", 0.9)]);

        assert_eq!(training.run.session.series("accuracy"), [(2, 0.9)]);
    }

    #[rstest]
    #[case::the_only_set(None, labels([(SPLIT, "test")]))]
    #[case::a_named_set(Some("rotation"), labels([(SPLIT, "test"), (TEST_SET, "rotation")]))]
    fn test_results_are_scalars_of_their_set(
        mut training: Training,
        #[case] set: Option<&str>,
        #[case] expected: std::collections::BTreeMap<String, String>,
    ) {
        training.recorder.record_test(set, [("accuracy", 0.88)]);

        assert!(matches!(
            training.events().as_slice(),
            [Event::Scalars { labels, .. }] if *labels == expected
        ));
    }

    #[rstest]
    fn the_value_of_an_epoch_is_found_by_the_epochs_own_number(mut training: Training) {
        training
            .recorder
            .record_epoch(5, Split::Valid, [("loss", 0.35)]);

        assert_eq!(
            [1, 5].map(|epoch| training.recorder.epoch_value("loss", epoch, Split::Valid)),
            [None, Some(0.35)]
        );
    }

    #[rstest]
    fn each_split_of_an_epoch_has_its_own_value(mut training: Training) {
        training
            .recorder
            .record_epoch(1, Split::Train, [("loss", 0.3)]);
        training
            .recorder
            .record_epoch(1, Split::Valid, [("loss", 0.35)]);

        assert_eq!(
            training.recorder.epoch_value("loss", 1, Split::Train),
            Some(0.3)
        );
    }
}
