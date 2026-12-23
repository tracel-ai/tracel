use std::sync::Mutex;

use tracel_experiment::error::{ExperimentError, ExperimentErrorKind};
use tracel_experiment::session::{BundleFn, Event, ExperimentCompletion, ExperimentSession};
use tracel_experiment::{ArtifactKind, ExperimentRunControl};

use chrono::Utc;
use crossbeam::channel::Sender;
use tracel_artifact::bundle::FsBundle;
use tracel_client::WebSocketClient;
use tracel_client::websocket::ExperimentMessage;

use super::message::{completion_message, event_message};
use super::socket::ExperimentSocket;
use super::socket::{SocketCommand, ThreadError};

struct ActiveSession {
    sender: Sender<SocketCommand>,
    socket: ExperimentSocket,
}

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
pub struct RemoteExperimentSession {
    artifact_uploader: BoxedArtifactUploader,
    active: Mutex<Option<ActiveSession>>,
}

impl RemoteExperimentSession {
    /// Opens a session over `websocket`, handing artifacts to `artifact_uploader`.
    pub fn new(
        artifact_uploader: Box<dyn ArtifactUploader + Send + Sync>,
        websocket: WebSocketClient,
        control: ExperimentRunControl,
    ) -> Self {
        let (sender, receiver) = crossbeam::channel::unbounded();
        let socket = ExperimentSocket::new(websocket, receiver, control);

        Self {
            artifact_uploader,
            active: Mutex::new(Some(ActiveSession { sender, socket })),
        }
    }

    fn send(&self, message: ExperimentMessage) -> Result<(), ExperimentError> {
        let guard = self.active.lock().unwrap();
        let active = guard.as_ref().ok_or_else(|| {
            ExperimentError::new(
                ExperimentErrorKind::AlreadyFinished,
                "Experiment run has already finished",
            )
        })?;

        active
            .sender
            .send(SocketCommand::Message(message))
            .map_err(|_| {
                ExperimentError::new(
                    ExperimentErrorKind::Internal,
                    "Failed to send message to experiment session",
                )
            })
    }
}

/// Only a dead connection waits this out; the writes themselves are synchronous.
const FLUSH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

impl ExperimentSession for RemoteExperimentSession {
    fn record_event(&self, event: Event) -> Result<(), ExperimentError> {
        self.send(event_message(event, Utc::now()))
    }

    fn flush(&self) -> Result<(), ExperimentError> {
        let (ack, acked) = crossbeam::channel::bounded(1);
        {
            let guard = self.active.lock().unwrap();
            let Some(active) = guard.as_ref() else {
                // A finished session already drained on the way out.
                return Ok(());
            };
            active.sender.send(SocketCommand::Flush(ack)).map_err(|_| {
                ExperimentError::new(
                    ExperimentErrorKind::Internal,
                    "The experiment socket is no longer accepting events",
                )
            })?;
        }

        acked.recv_timeout(FLUSH_TIMEOUT).map_err(|_| {
            ExperimentError::new(
                ExperimentErrorKind::Internal,
                "The experiment socket did not confirm delivery in time",
            )
        })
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
        let active = self.active.lock().unwrap().take().ok_or_else(|| {
            ExperimentError::new(
                ExperimentErrorKind::AlreadyFinished,
                "Experiment run has already finished",
            )
        })?;

        let send_result = active
            .sender
            .send(SocketCommand::Message(completion_message(completion)));
        drop(active.sender);

        let join_result = active.socket.join();

        if send_result.is_err() {
            return Err(ExperimentError::new(
                ExperimentErrorKind::Internal,
                "Failed to send experiment completion to remote session",
            ));
        }

        match join_result {
            Ok(_thread) => Ok(()),
            Err(ThreadError::WebSocket(err)) => {
                tracing::warn!("WebSocket failure during experiment finish: {err}");
                Ok(())
            }
            Err(ThreadError::Panic) => Err(ExperimentError::new(
                ExperimentErrorKind::Internal,
                "Experiment background thread panicked",
            )),
        }
    }
}
