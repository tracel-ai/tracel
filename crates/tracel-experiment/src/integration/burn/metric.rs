use std::collections::HashMap;

use burn::train::logger::MetricLogger;
use burn::train::metric::store::{self, EpochSummary, MetricsUpdate};
use burn::train::metric::{self, MetricAttributes, MetricId, NumericEntry};

use crate::training::{Split, TrainingLogger};
use crate::{ExperimentRunHandle, MetricDefinition, MetricGoal};

/// Experiment-backed implementation of Burn's [`MetricLogger`] trait.
///
/// It logs through a [`TrainingLogger`] the values of each training batch, and those Burn computes
/// over a whole epoch of the training and validation data. The values of single validation batches
/// are not logged, and neither are those of a test: Burn's evaluator takes no metric logger.
///
/// Prefer [`crate::integration::burn::ExperimentTrainingExt::metric_logger`] when you already
/// have an [`ExperimentRun`][crate::ExperimentRun] in scope.
pub struct ExperimentMetricLogger {
    experiment: ExperimentRunHandle,
    training: TrainingLogger,
    metric_names: HashMap<MetricId, String>,
    epoch_values: HashMap<(String, usize, store::Split), f64>,
}

impl ExperimentMetricLogger {
    /// Create a metric logger backed by the provided experiment run.
    pub fn new(experiment: impl Into<ExperimentRunHandle>) -> Self {
        let experiment = experiment.into();
        Self {
            training: TrainingLogger::new(&experiment),
            experiment,
            metric_names: HashMap::new(),
            epoch_values: HashMap::new(),
        }
    }
}

impl MetricLogger for ExperimentMetricLogger {
    fn log(&mut self, update: MetricsUpdate, epoch: usize, split: &store::Split) {
        let logged_split = match split {
            store::Split::Train => Split::Train,
            store::Split::Valid => Split::Valid,
            store::Split::Test(_) => return,
        };
        let mut batch = Vec::new();
        let mut whole = Vec::new();
        for numeric in update.entries_numeric {
            let (Some(name), Some(entry)) = (
                self.metric_names.get(&numeric.entry.metric_id),
                numeric.numeric_entry,
            ) else {
                continue;
            };
            let values = match entry {
                NumericEntry::Final(_) => &mut whole,
                NumericEntry::Value(_) | NumericEntry::Aggregated { .. } => &mut batch,
            };
            values.push((name.clone(), entry.current()));
        }

        self.training.start_epoch(epoch as u64);
        if !batch.is_empty() && logged_split == Split::Train {
            self.training.log_batch(batch);
        }
        if !whole.is_empty() {
            self.epoch_values.extend(
                whole
                    .iter()
                    .map(|(name, value)| ((name.clone(), epoch, split.clone()), *value)),
            );
            self.training.log_split(logged_split, whole);
        }
    }

    /// The value Burn computed over `epoch`, with which its early stopping and its choice of the
    /// best checkpoint decide.
    fn read_numeric(
        &mut self,
        name: &str,
        epoch: usize,
        split: &store::Split,
    ) -> Result<Vec<NumericEntry>, String> {
        let value = self
            .epoch_values
            .get(&(name.to_string(), epoch, split.clone()));
        Ok(value
            .copied()
            .map(NumericEntry::Final)
            .into_iter()
            .collect())
    }

    fn log_metric_definition(&mut self, definition: metric::MetricDefinition) {
        let name = definition.name.to_string();
        self.metric_names.insert(definition.metric_id, name.clone());

        let MetricAttributes::Numeric(numeric) = definition.attributes else {
            return;
        };
        let goal = match numeric.higher_is_better {
            true => MetricGoal::Maximize,
            false => MetricGoal::Minimize,
        };
        self.experiment.define_metric(
            name,
            MetricDefinition {
                description: definition.description,
                unit: numeric.unit,
                goal: Some(goal),
                axis: false,
            },
        );
    }

    fn log_epoch_summary(&mut self, _summary: EpochSummary) {}
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use burn::train::metric::store::NumericMetricUpdate;
    use burn::train::metric::{MetricEntry, NumericAttributes, SerializedEntry};
    use rstest::{fixture, rstest};

    use super::*;
    use crate::session::Event;
    use crate::test_support::{MockRun, mock_run};

    const LOSS: &str = "Loss";

    struct BurnTraining {
        logger: ExperimentMetricLogger,
        run: MockRun,
    }

    impl BurnTraining {
        fn log(&mut self, epoch: usize, split: &store::Split, entry: NumericEntry) {
            let update = NumericMetricUpdate {
                entry: MetricEntry::new(
                    loss_id(),
                    SerializedEntry::new(String::new(), String::new()),
                ),
                numeric_entry: Some(entry),
                running_entry: None,
            };
            self.logger
                .log(MetricsUpdate::new(vec![], vec![update]), epoch, split);
        }

        fn definitions(&self) -> Vec<MetricDefinition> {
            let events = self.run.session.events.lock().unwrap();
            events
                .iter()
                .filter_map(|event| match event {
                    Event::MetricDefinition { definition, .. } => Some(definition.clone()),
                    _ => None,
                })
                .collect()
        }
    }

    fn loss_id() -> MetricId {
        MetricId::new(Arc::new(LOSS.to_string()))
    }

    fn definition(attributes: MetricAttributes) -> metric::MetricDefinition {
        metric::MetricDefinition {
            metric_id: loss_id(),
            name: Arc::new(LOSS.to_string()),
            description: None,
            attributes,
        }
    }

    fn numeric(higher_is_better: bool) -> MetricAttributes {
        MetricAttributes::Numeric(NumericAttributes {
            unit: Some("nats".to_string()),
            higher_is_better,
        })
    }

    #[fixture]
    fn undefined(mock_run: MockRun) -> BurnTraining {
        BurnTraining {
            logger: ExperimentMetricLogger::new(&mock_run.run),
            run: mock_run,
        }
    }

    #[fixture]
    fn training(mut undefined: BurnTraining) -> BurnTraining {
        undefined
            .logger
            .log_metric_definition(definition(numeric(false)));
        undefined
    }

    #[rstest]
    #[case::lower_is_better(false, MetricGoal::Minimize)]
    #[case::higher_is_better(true, MetricGoal::Maximize)]
    fn a_numeric_metric_is_defined_with_its_unit_and_goal(
        #[from(undefined)] mut training: BurnTraining,
        #[case] higher_is_better: bool,
        #[case] goal: MetricGoal,
    ) {
        training
            .logger
            .log_metric_definition(definition(numeric(higher_is_better)));

        assert_eq!(
            training.definitions(),
            [MetricDefinition::new().with_unit("nats").with_goal(goal)]
        );
    }

    #[rstest]
    fn a_metric_that_is_not_numeric_is_not_defined(#[from(undefined)] mut training: BurnTraining) {
        training
            .logger
            .log_metric_definition(definition(MetricAttributes::None));

        assert_eq!(training.definitions(), []);
    }

    #[rstest]
    #[case::value(NumericEntry::Value(0.4))]
    #[case::aggregated(NumericEntry::Aggregated { aggregated_value: 0.4, count: 32 })]
    fn a_training_batch_is_a_step(mut training: BurnTraining, #[case] entry: NumericEntry) {
        training.log(1, &store::Split::Train, entry);

        assert_eq!(training.run.session.series(LOSS), [(1, 0.4)]);
    }

    #[rstest]
    #[case::validation(store::Split::Valid)]
    #[case::test(store::Split::Test(None))]
    fn a_batch_the_model_does_not_train_on_is_not_logged(
        mut training: BurnTraining,
        #[case] split: store::Split,
    ) {
        training.log(1, &split, NumericEntry::Value(0.4));

        assert_eq!(training.run.session.metric_labels(), []);
    }

    #[rstest]
    fn an_epoch_without_a_numeric_batch_keeps_its_values(mut training: BurnTraining) {
        training.log(1, &store::Split::Valid, NumericEntry::Final(0.4));
        training.log(2, &store::Split::Valid, NumericEntry::Final(0.3));

        assert_eq!(training.run.session.series(LOSS), [(1, 0.4), (2, 0.3)]);
    }

    #[rstest]
    fn burn_reads_the_value_of_the_epoch_it_asks_for(mut training: BurnTraining) {
        training.log(5, &store::Split::Valid, NumericEntry::Final(0.35));

        let read = training
            .logger
            .read_numeric(LOSS, 1, &store::Split::Valid)
            .unwrap();

        assert!(read.is_empty());
    }

    #[rstest]
    #[case::train(store::Split::Train)]
    #[case::validation(store::Split::Valid)]
    fn burn_reads_back_the_value_of_an_epoch_and_not_of_its_batches(
        mut training: BurnTraining,
        #[case] split: store::Split,
    ) {
        training.log(5, &split, NumericEntry::Value(0.4));
        training.log(5, &split, NumericEntry::Final(0.35));

        let read = training.logger.read_numeric(LOSS, 5, &split).unwrap();

        assert!(matches!(read.as_slice(), [NumericEntry::Final(0.35)]));
    }
}
