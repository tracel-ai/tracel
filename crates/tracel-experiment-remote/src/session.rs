use std::sync::{Mutex, Once};
use std::time::Duration;

use chrono::Utc;
use tracel_artifact::bundle::FsBundle;
use tracel_client::WebSocketClient;
use tracel_experiment::error::{ExperimentError, ExperimentErrorKind};
use tracel_experiment::session::{BundleFn, Event, ExperimentCompletion, ExperimentSession};
use tracel_experiment::{ArtifactKind, ExperimentRunControl};

use crate::labels::is_stored;
use crate::message::{completion_message, event_message};
use crate::queue::MessageQueue;
use crate::socket::{ExperimentSocket, Retry};

/// An artifact that could not be handed to the backend.
#[derive(Debug, thiserror::Error)]
#[error("Failed to upload artifact: {message}")]
pub struct ArtifactUploadError {
    /// What went wrong.
    pub message: String,
    /// The backend's own error, when it reported one.
    #[source]
    pub source: Option<Box<dyn std::error::Error + Send + Sync>>,
}

/// Sends a run's artifacts wherever the backend keeps them.
pub trait ArtifactUploader {
    /// Uploads one bundle under `name`.
    fn upload(
        &self,
        name: &str,
        kind: ArtifactKind,
        bundle: &FsBundle,
    ) -> Result<(), ArtifactUploadError>;
}

/// An [`ArtifactUploader`] a session can own.
pub type BoxedArtifactUploader = Box<dyn ArtifactUploader + Send + Sync>;

/// An [`ExperimentSession`] that speaks the Tracel remote experiment protocol over a websocket.
///
/// A server that cannot be reached neither ends the session nor fails the run: what the run records
/// waits, up to a limit, and is sent once the server is back. A run that ends meanwhile waits a
/// minute more for it, then finishes, and logs that its end was not recorded.
pub struct RemoteExperimentSession {
    artifact_uploader: BoxedArtifactUploader,
    socket: Mutex<Option<ExperimentSocket>>,
    label_warning: Once,
}

impl RemoteExperimentSession {
    /// Opens a session over `websocket`, handing artifacts to `artifact_uploader`.
    pub fn new(
        artifact_uploader: BoxedArtifactUploader,
        websocket: WebSocketClient,
        control: ExperimentRunControl,
    ) -> Self {
        let socket = ExperimentSocket::new(websocket, control, Retry::default());
        Self {
            artifact_uploader,
            socket: Mutex::new(Some(socket)),
            label_warning: Once::new(),
        }
    }

    /// The queue of the run, to use without the lock: what it logs can be recorded by this very
    /// session.
    fn queue(&self) -> Result<MessageQueue, ExperimentError> {
        self.socket
            .lock()
            .unwrap()
            .as_ref()
            .map(|socket| socket.queue().clone())
            .ok_or_else(already_finished)
    }
}

/// Only a dead connection waits this out; the writes themselves are synchronous.
const FLUSH_TIMEOUT: Duration = Duration::from_secs(2);

impl ExperimentSession for RemoteExperimentSession {
    fn record_event(&self, event: Event) -> Result<(), ExperimentError> {
        if let Event::Metrics { values, .. } | Event::Scalars(values) = &event {
            let refused = values
                .labels
                .iter()
                .find(|(key, value)| !is_stored(key, value));
            if let Some((key, value)) = refused {
                self.label_warning.call_once(|| {
                    tracing::warn!(
                        key,
                        value,
                        "The server stores none of the metrics logged under this label"
                    );
                });
            }
        }
        let message = event_message(event, Utc::now());
        self.queue()?.push(message).map_err(|error| {
            ExperimentError::with_source(
                ExperimentErrorKind::Internal,
                "Failed to send message to experiment session",
                error,
            )
        })
    }

    fn flush(&self) -> Result<(), ExperimentError> {
        // A finished session already drained on the way out.
        match self.queue() {
            Ok(queue) if !queue.flush(FLUSH_TIMEOUT) => Err(ExperimentError::new(
                ExperimentErrorKind::Internal,
                "The experiment socket did not confirm delivery in time",
            )),
            _ => Ok(()),
        }
    }

    fn save_artifact(
        &self,
        name: &str,
        kind: ArtifactKind,
        artifact: Box<BundleFn>,
    ) -> Result<(), ExperimentError> {
        let mut bundle = FsBundle::temp().map_err(|err| {
            ExperimentError::with_source(
                ExperimentErrorKind::Artifact,
                "Failed to create temporary bundle for artifact upload",
                err,
            )
        })?;

        artifact(&mut bundle)?;

        self.artifact_uploader
            .upload(name, kind, &bundle)
            .map_err(|err| {
                ExperimentError::with_source(
                    ExperimentErrorKind::Artifact,
                    "Failed to upload experiment artifact",
                    err,
                )
            })
    }

    fn finish(&self, completion: ExperimentCompletion) -> Result<(), ExperimentError> {
        let socket = self.socket.lock().unwrap().take();
        socket
            .ok_or_else(already_finished)?
            .complete(completion_message(completion))
            .map_err(|_| {
                ExperimentError::new(
                    ExperimentErrorKind::Internal,
                    "Experiment background thread panicked",
                )
            })
    }
}

fn already_finished() -> ExperimentError {
    ExperimentError::new(
        ExperimentErrorKind::AlreadyFinished,
        "Experiment run has already finished",
    )
}
