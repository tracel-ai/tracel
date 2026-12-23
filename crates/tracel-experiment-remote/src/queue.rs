//! The messages of a run that wait to be sent.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crossbeam::channel::{Receiver, SendTimeoutError, Sender, TrySendError};
use tracel_client::websocket::ExperimentMessage;

/// How long a message waits for room before looking again whether the server is still there.
const ROOM_CHECK: Duration = Duration::from_millis(100);

/// Commands are carried out in order, so an acknowledged flush proves that everything queued
/// before it was sent.
pub enum Command {
    Send(ExperimentMessage),
    Flush(Sender<()>),
}

/// The end of the queue a run puts its messages in.
///
/// A full queue makes the run wait for a server that is slower than it, and loses new messages
/// while there is no server to wait for.
#[derive(Clone)]
pub struct MessageQueue {
    commands: Sender<Command>,
    server: ServerStatus,
    discarding: Arc<AtomicBool>,
}

/// Whether the server a run is recorded by can be reached.
#[derive(Clone, Default)]
pub struct ServerStatus {
    unreachable: Arc<AtomicBool>,
}

impl ServerStatus {
    pub fn set_unreachable(&self, unreachable: bool) {
        self.unreachable.store(unreachable, Ordering::Relaxed);
    }

    fn is_unreachable(&self) -> bool {
        self.unreachable.load(Ordering::Relaxed)
    }
}

/// Why a message was not queued.
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum QueueError {
    #[error("the server cannot be reached and too many messages already wait for it")]
    Full,
    #[error("the thread that sends the messages of the run has stopped")]
    Stopped,
}

impl MessageQueue {
    /// A queue that holds up to `capacity` messages, and the end they are taken from.
    pub fn new(capacity: usize, server: ServerStatus) -> (Self, Receiver<Command>) {
        let (commands, receiver) = crossbeam::channel::bounded(capacity);
        let queue = Self {
            commands,
            server,
            discarding: Arc::default(),
        };
        (queue, receiver)
    }

    /// Queues `message`, in order.
    pub fn push(&self, message: ExperimentMessage) -> Result<(), QueueError> {
        let mut command = match self.commands.try_send(Command::Send(message)) {
            Ok(()) => return Ok(()),
            Err(TrySendError::Disconnected(_)) => return Err(QueueError::Stopped),
            Err(TrySendError::Full(command)) => command,
        };
        while !self.server.is_unreachable() {
            command = match self.commands.send_timeout(command, ROOM_CHECK) {
                Ok(()) => return Ok(()),
                Err(SendTimeoutError::Disconnected(_)) => return Err(QueueError::Stopped),
                Err(SendTimeoutError::Timeout(command)) => command,
            };
        }
        if !self.discarding.swap(true, Ordering::Relaxed) {
            tracing::warn!("{}: what the run records now is lost", QueueError::Full);
        }
        Err(QueueError::Full)
    }

    /// Waits up to `timeout` until everything queued so far has been sent, and says whether it was.
    pub fn flush(&self, timeout: Duration) -> bool {
        let (sent, all_sent) = crossbeam::channel::bounded(1);
        self.commands
            .send_timeout(Command::Flush(sent), timeout)
            .is_ok()
            && all_sent.recv_timeout(timeout).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use rstest::{fixture, rstest};

    use super::*;

    struct FullQueue {
        queue: MessageQueue,
        receiver: Receiver<Command>,
        server: ServerStatus,
    }

    fn message() -> ExperimentMessage {
        ExperimentMessage::Error("one".to_string())
    }

    #[fixture]
    fn full() -> FullQueue {
        let server = ServerStatus::default();
        let (queue, receiver) = MessageQueue::new(1, server.clone());
        queue.push(message()).unwrap();
        FullQueue {
            queue,
            receiver,
            server,
        }
    }

    #[rstest]
    fn a_message_for_an_unreachable_server_is_lost_once_the_queue_is_full(full: FullQueue) {
        full.server.set_unreachable(true);

        assert_eq!(full.queue.push(message()), Err(QueueError::Full));
    }

    #[rstest]
    fn a_message_waits_for_a_server_slower_than_the_run(full: FullQueue) {
        let FullQueue {
            queue, receiver, ..
        } = full;
        let pushed = std::thread::spawn(move || queue.push(message()));

        let received = receiver.iter().count();

        assert_eq!((pushed.join().unwrap(), received), (Ok(()), 2));
    }

    #[rstest]
    fn a_message_is_refused_once_nothing_sends_it(full: FullQueue) {
        drop(full.receiver);

        assert_eq!(full.queue.push(message()), Err(QueueError::Stopped));
    }
}
