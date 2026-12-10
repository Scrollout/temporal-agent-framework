//! One shared `LISTEN` connection with in-process fan-out (research R5 "Live fan-out"; T180).
//!
//! Each open event stream of a running run used to hold its own pool connection, so open
//! streams could take the whole pool and starve start, stop, get and ingest. Now one task owns
//! one [`PgListener`] (one pool connection) for all streams:
//!
//! - The first stream of a run sends `LISTEN run_<hex>`; later streams of that run share it.
//! - When the last stream of a run is dropped, the task sends `UNLISTEN` for that channel.
//!   When no stream is left at all, the connection goes back to the pool.
//! - A notification bumps a counter of the run's channel; each stream waits on that counter.
//! - A lost connection wakes every stream: a notification sent meanwhile is lost, so each
//!   stream reads its run again. The listener reconnects and listens on all channels again.
//!
//! The task starts at the first [`ListenHub::subscribe`] and ends when every handle is dropped
//! or the pool is closed.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use sqlx::PgPool;
use sqlx::postgres::{PgListener, PgNotification};
use tokio::sync::{mpsc, oneshot, watch};

use super::{StoreError, StoreResult};

/// Wait after a listener error before the next connection attempt.
const RETRY_DELAY: Duration = Duration::from_secs(1);

enum Command {
    /// Listen on `channel` (if not yet) and return a receiver of its change counter. The reply
    /// comes after `LISTEN` ran, so a change after the reply wakes the receiver.
    Subscribe {
        channel: String,
        reply: oneshot::Sender<StoreResult<watch::Receiver<u64>>>,
    },
    /// A receiver of `channel` was dropped. If it was the last one: `UNLISTEN`.
    Release { channel: String },
}

/// Handle on the shared listener task. Cheap to clone.
#[derive(Clone)]
pub(crate) struct ListenHub {
    pool: PgPool,
    commands: Arc<OnceLock<mpsc::UnboundedSender<Command>>>,
}

impl ListenHub {
    pub(crate) fn new(pool: PgPool) -> Self {
        Self {
            pool,
            commands: Arc::new(OnceLock::new()),
        }
    }

    /// The command queue of the task; starts the task at the first call.
    fn commands(&self) -> &mpsc::UnboundedSender<Command> {
        self.commands.get_or_init(|| {
            let (tx, rx) = mpsc::unbounded_channel();
            tokio::spawn(run(self.pool.clone(), rx));
            tx
        })
    }

    /// Listens on `channel`. Returns when `LISTEN` is active.
    pub(crate) async fn subscribe(&self, channel: String) -> StoreResult<Subscription> {
        let commands = self.commands().clone();
        let (reply, answer) = oneshot::channel();
        commands
            .send(Command::Subscribe {
                channel: channel.clone(),
                reply,
            })
            .map_err(|_| StoreError::ListenerClosed)?;
        let receiver = answer.await.map_err(|_| StoreError::ListenerClosed)??;
        Ok(Subscription {
            receiver: Some(receiver),
            channel,
            commands,
        })
    }
}

/// One stream's share of the listener. Dropping it releases the channel.
pub(crate) struct Subscription {
    receiver: Option<watch::Receiver<u64>>,
    channel: String,
    commands: mpsc::UnboundedSender<Command>,
}

impl Subscription {
    /// Waits for the next change of the channel (or a lost connection).
    pub(crate) async fn changed(&mut self) -> StoreResult<()> {
        match self.receiver.as_mut() {
            Some(receiver) => receiver
                .changed()
                .await
                .map_err(|_| StoreError::ListenerClosed),
            None => Err(StoreError::ListenerClosed),
        }
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        // Drop the receiver first: the task counts the receivers that are left.
        drop(self.receiver.take());
        let _ = self.commands.send(Command::Release {
            channel: std::mem::take(&mut self.channel),
        });
    }
}

/// State of the listener task.
struct Hub {
    pool: PgPool,
    listener: Option<PgListener>,
    channels: HashMap<String, watch::Sender<u64>>,
}

impl Hub {
    fn wake(sender: &watch::Sender<u64>) {
        sender.send_modify(|n| *n = n.wrapping_add(1));
    }

    fn wake_all(&self) {
        self.channels.values().for_each(Self::wake);
    }

    /// The connected listener. A new one listens on every known channel and wakes every
    /// stream: a notification sent while no listener existed is lost.
    async fn listener(&mut self) -> StoreResult<&mut PgListener> {
        if self.listener.is_none() {
            let mut listener = PgListener::connect_with(&self.pool).await?;
            listener
                .listen_all(self.channels.keys().map(String::as_str))
                .await?;
            self.listener = Some(listener);
            self.wake_all();
        }
        Ok(self.listener.as_mut().expect("listener set above"))
    }

    async fn subscribe(&mut self, channel: String) -> StoreResult<watch::Receiver<u64>> {
        // A new listener listens on every known channel, this one included.
        let known = self.channels.contains_key(&channel);
        let listener = self.listener().await?;
        if !known && let Err(e) = listener.listen(&channel).await {
            // The connection state is unknown: start over at the next use.
            self.listener = None;
            return Err(e.into());
        }
        let sender = self
            .channels
            .entry(channel)
            .or_insert_with(|| watch::channel(0).0);
        Ok(sender.subscribe())
    }

    async fn release(&mut self, channel: String) {
        let unused = self
            .channels
            .get(&channel)
            .is_some_and(|s| s.receiver_count() == 0);
        if !unused {
            return;
        }
        self.channels.remove(&channel);
        if self.channels.is_empty() {
            // No stream left: give the connection back to the pool (the drop runs
            // `UNLISTEN *`), so an idle service holds no listening connection.
            self.listener = None;
            return;
        }
        if let Some(listener) = self.listener.as_mut()
            && let Err(e) = listener.unlisten(&channel).await
        {
            tracing::warn!(error = %e, "UNLISTEN failed: the listener reconnects");
            self.listener = None;
        }
    }

    fn notified(&self, notification: &PgNotification) {
        if let Some(sender) = self.channels.get(notification.channel()) {
            Self::wake(sender);
        }
    }
}

/// Waits for the next notification. Pending while no channel is in use. Reconnects if needed.
async fn next_notification(hub: &mut Hub) -> StoreResult<Option<PgNotification>> {
    if hub.channels.is_empty() {
        return std::future::pending().await;
    }
    // `try_recv` is cancel-safe: a full message is consumed only when it is returned.
    Ok(hub.listener().await?.try_recv().await?)
}

async fn run(pool: PgPool, mut commands: mpsc::UnboundedReceiver<Command>) {
    let mut hub = Hub {
        pool,
        listener: None,
        channels: HashMap::new(),
    };
    loop {
        tokio::select! {
            command = commands.recv() => match command {
                None => return,
                Some(Command::Subscribe { channel, reply }) => {
                    let _ = reply.send(hub.subscribe(channel).await);
                }
                Some(Command::Release { channel }) => hub.release(channel).await,
            },
            received = next_notification(&mut hub) => match received {
                Ok(Some(notification)) => hub.notified(&notification),
                // Connection lost and back: notifications in between are lost.
                Ok(None) => hub.wake_all(),
                Err(e) => {
                    hub.listener = None;
                    hub.wake_all();
                    if hub.pool.is_closed() {
                        return;
                    }
                    tracing::error!(error = %e, "the shared run listener failed: reconnecting");
                    tokio::time::sleep(RETRY_DELAY).await;
                }
            },
        }
    }
}
