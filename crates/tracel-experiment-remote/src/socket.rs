//! The thread that sends the messages of a run and receives what the server asks of it.

use std::num::NonZeroU64;
use std::ops::ControlFlow;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam::channel::{Receiver, RecvTimeoutError, Sender};
use tracel_client::WebSocketClient;
use tracel_client::websocket::{ExperimentMessage, ServerMessage, WebSocketError};
use tracel_experiment::{ActivityId, ExperimentRunControl};

use crate::queue::{Command, MessageQueue, ServerStatus};

/// A run that logs 20 messages a second fills this in close to an hour. At a kilobyte a message it
/// is 64 MB of the memory of the program.
const QUEUE_CAPACITY: usize = 65_536;

/// How long the thread waits for a message before looking for one from the server.
const POLL: Duration = Duration::from_millis(50);

/// Well inside the idle timeout of the proxies between a run and the server: a run can go
/// minutes without a message (a kernel autotune, a cold compile), and a proxy that closes
/// the connection meanwhile ends the run on the server.
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(20);

/// A connection to the server that opens itself again, when it is used, after it was lost.
pub trait Connection: Send + 'static {
    fn send(&mut self, message: &ExperimentMessage) -> Result<(), WebSocketError>;
    fn ping(&mut self) -> Result<(), WebSocketError>;
    fn receive(&mut self) -> Result<Option<ServerMessage>, WebSocketError>;
    /// Closes the connection once everything sent has been read.
    fn close(&mut self) -> Result<(), WebSocketError>;
}

impl Connection for WebSocketClient {
    fn send(&mut self, message: &ExperimentMessage) -> Result<(), WebSocketError> {
        WebSocketClient::send(self, message)
    }

    fn ping(&mut self) -> Result<(), WebSocketError> {
        self.send_keepalive_ping()
    }

    fn receive(&mut self) -> Result<Option<ServerMessage>, WebSocketError> {
        WebSocketClient::receive(self)
    }

    fn close(&mut self) -> Result<(), WebSocketError> {
        WebSocketClient::close(self)?;
        self.wait_until_closed()
    }
}

/// How a server that cannot be reached is tried again.
#[derive(Clone, Copy)]
pub struct Retry {
    /// The delay after the first failure, which doubles with each one.
    pub first_delay: Duration,
    pub longest_delay: Duration,
    /// How much longer to try once the run is over.
    pub after_the_run: Duration,
}

impl Default for Retry {
    fn default() -> Self {
        Self {
            first_delay: Duration::from_secs(1),
            longest_delay: Duration::from_secs(30),
            after_the_run: Duration::from_secs(60),
        }
    }
}

/// The messages of a run, sent by a thread of their own.
pub struct ExperimentSocket {
    queue: MessageQueue,
    /// Takes the completion of the run, and is dropped with the run.
    end: Sender<ExperimentMessage>,
    thread: JoinHandle<()>,
}

impl ExperimentSocket {
    pub fn new(connection: impl Connection, control: ExperimentRunControl, retry: Retry) -> Self {
        let server = ServerStatus::default();
        let (queue, commands) = MessageQueue::new(QUEUE_CAPACITY, server.clone());
        let (end, run_end) = crossbeam::channel::bounded(1);
        let sender = MessageSender {
            connection,
            commands,
            run_end,
            control,
            retry,
            server,
            unsent: None,
            completion: None,
            completing: false,
            outage: None,
            last_sent_at: Instant::now(),
        };
        Self {
            queue,
            end,
            thread: thread::spawn(move || sender.run()),
        }
    }

    /// Where the messages of the run go.
    pub fn queue(&self) -> &MessageQueue {
        &self.queue
    }

    /// Sends `completion` after everything else and closes the connection. A server that cannot
    /// be reached by then is given up on, which is logged.
    pub fn complete(self, completion: ExperimentMessage) -> thread::Result<()> {
        let Self { queue, end, thread } = self;
        let _ = end.send(completion);
        drop((end, queue));
        thread.join()
    }
}

struct MessageSender<C> {
    connection: C,
    commands: Receiver<Command>,
    /// Gives the completion of the run once it is over, then nothing.
    run_end: Receiver<ExperimentMessage>,
    control: ExperimentRunControl,
    retry: Retry,
    server: ServerStatus,
    /// The message to send next, kept until it is sent.
    unsent: Option<ExperimentMessage>,
    completion: Option<ExperimentMessage>,
    /// Whether the message to send next is the last one.
    completing: bool,
    outage: Option<Outage>,
    last_sent_at: Instant,
}

/// A time during which the server cannot be reached.
struct Outage {
    next_delay: Duration,
    give_up_at: Option<Instant>,
}

impl<C: Connection> MessageSender<C> {
    fn run(mut self) {
        loop {
            match self.exchange() {
                Ok(ControlFlow::Continue(())) => self.note_server_reached(),
                Ok(ControlFlow::Break(())) => break,
                Err(error) => {
                    if self.wait_to_retry(&error).is_break() {
                        let unsent = self.commands.len() + usize::from(self.unsent.is_some());
                        tracing::error!(%error, unsent, "The end of the run was not recorded: the server could not be reached");
                        return;
                    }
                }
            }
        }
        if let Err(error) = self.connection.close() {
            tracing::warn!(%error, "The connection of the run did not close cleanly");
        }
    }

    /// Takes one message from the server and sends it one.
    fn exchange(&mut self) -> Result<ControlFlow<()>, WebSocketError> {
        self.receive()?;
        if self.last_sent_at.elapsed() >= KEEPALIVE_INTERVAL {
            self.connection.ping()?;
            self.last_sent_at = Instant::now();
        }

        if self.unsent.is_none() {
            match self.commands.recv_timeout(POLL) {
                Ok(Command::Send(message)) => self.unsent = Some(message),
                Ok(Command::Flush(sent)) => _ = sent.send(()),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    self.is_run_over(Duration::ZERO);
                    self.unsent = self.completion.take();
                    self.completing = true;
                }
            }
        }
        if let Some(message) = &self.unsent {
            self.connection.send(message)?;
            self.unsent = None;
            self.last_sent_at = Instant::now();
        }
        Ok(match self.completing {
            true => ControlFlow::Break(()),
            false => ControlFlow::Continue(()),
        })
    }

    fn receive(&mut self) -> Result<(), WebSocketError> {
        match self.connection.receive() {
            Ok(Some(ServerMessage::CancelRequested)) => {
                tracing::info!("Received server cancel request, triggering cancellation token");
                self.control.cancel_run();
            }
            Ok(Some(ServerMessage::ActivityCancelRequested { id })) => self.cancel_activity(id),
            Ok(None) => {}
            Err(WebSocketError::SerializationError(error)) => {
                tracing::warn!(
                    error,
                    "Received a message from the server that is not known"
                );
            }
            Err(error) => return Err(error),
        }
        Ok(())
    }

    fn cancel_activity(&self, id: u64) {
        let Some(activity) = NonZeroU64::new(id).map(ActivityId::new) else {
            tracing::warn!("Received activity cancellation request with id 0");
            return;
        };
        if self.control.cancel_activity(activity) {
            tracing::info!(activity_id = id, "Received activity cancel request");
        } else {
            tracing::warn!(
                activity_id = id,
                "Received cancel request for unknown or non-cancellable activity"
            );
        }
    }

    fn note_server_reached(&mut self) {
        if self.outage.take().is_some() {
            self.server.set_unreachable(false);
            tracing::info!("The server can be reached again: sending what the run recorded since");
        }
    }

    /// Waits before the server is tried again, or breaks when it is time to give up on it.
    fn wait_to_retry(&mut self, error: &WebSocketError) -> ControlFlow<()> {
        let mut outage = self.outage.take().unwrap_or_else(|| {
            self.server.set_unreachable(true);
            tracing::warn!(%error, "The server cannot be reached: the run goes on, and what it records waits");
            Outage {
                next_delay: self.retry.first_delay,
                give_up_at: None,
            }
        });
        let delay = outage.next_delay;
        outage.next_delay = (delay * 2).min(self.retry.longest_delay);

        if self.is_run_over(delay) {
            let now = Instant::now();
            let give_up_at = *outage
                .give_up_at
                .get_or_insert(now + self.retry.after_the_run);
            if now >= give_up_at {
                return ControlFlow::Break(());
            }
            thread::sleep(self.retry.first_delay);
        }
        self.outage = Some(outage);
        ControlFlow::Continue(())
    }

    /// Whether the run is over, waiting up to `timeout` for it to be.
    fn is_run_over(&mut self, timeout: Duration) -> bool {
        match self.run_end.recv_timeout(timeout) {
            Ok(completion) => {
                self.completion = Some(completion);
                true
            }
            Err(RecvTimeoutError::Disconnected) => true,
            Err(RecvTimeoutError::Timeout) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use rstest::rstest;

    use super::*;

    const RETRY_AT_ONCE: Retry = Retry {
        first_delay: Duration::ZERO,
        longest_delay: Duration::ZERO,
        after_the_run: Duration::from_secs(60),
    };

    #[derive(Default)]
    struct FakeConnection {
        sent: Arc<Mutex<Vec<String>>>,
        failed_sends: usize,
        failed_receives: usize,
        request: Option<ServerMessage>,
    }

    fn fails(times: &mut usize) -> Result<(), WebSocketError> {
        if *times == 0 {
            return Ok(());
        }
        *times -= 1;
        Err(WebSocketError::ConnectionError("refused".to_string()))
    }

    impl Connection for FakeConnection {
        fn send(&mut self, message: &ExperimentMessage) -> Result<(), WebSocketError> {
            fails(&mut self.failed_sends)?;
            let ExperimentMessage::Error(name) = message else {
                panic!("{message:?} was not sent by the test");
            };
            self.sent.lock().unwrap().push(name.clone());
            Ok(())
        }

        fn ping(&mut self) -> Result<(), WebSocketError> {
            Ok(())
        }

        fn receive(&mut self) -> Result<Option<ServerMessage>, WebSocketError> {
            fails(&mut self.failed_receives)?;
            Ok(self.request.take())
        }

        fn close(&mut self) -> Result<(), WebSocketError> {
            Ok(())
        }
    }

    fn message(name: &str) -> ExperimentMessage {
        ExperimentMessage::Error(name.to_string())
    }

    #[rstest]
    #[case::none(0, 0)]
    #[case::found_when_sending(3, 0)]
    #[case::found_when_receiving(0, 3)]
    fn everything_is_sent_once_and_in_order_whatever_the_outage(
        #[case] failed_sends: usize,
        #[case] failed_receives: usize,
    ) {
        let connection = FakeConnection {
            failed_sends,
            failed_receives,
            ..Default::default()
        };
        let sent = connection.sent.clone();
        let socket = ExperimentSocket::new(connection, Default::default(), RETRY_AT_ONCE);
        socket.queue().push(message("first")).unwrap();
        socket.queue().push(message("second")).unwrap();

        socket.complete(message("completion")).unwrap();

        assert_eq!(*sent.lock().unwrap(), ["first", "second", "completion"]);
    }

    #[test]
    fn a_run_ends_without_a_server_that_never_comes_back() {
        let connection = FakeConnection {
            failed_sends: usize::MAX,
            ..Default::default()
        };
        let retry = Retry {
            after_the_run: Duration::ZERO,
            ..RETRY_AT_ONCE
        };
        let socket = ExperimentSocket::new(connection, Default::default(), retry);

        assert!(socket.complete(message("completion")).is_ok());
    }

    #[test]
    fn a_run_is_cancelled_when_the_server_asks() {
        let connection = FakeConnection {
            request: Some(ServerMessage::CancelRequested),
            ..Default::default()
        };
        let control = ExperimentRunControl::default();
        let socket = ExperimentSocket::new(connection, control.clone(), RETRY_AT_ONCE);

        socket.complete(message("completion")).unwrap();

        assert!(control.cancel_token().is_cancelled());
    }
}
