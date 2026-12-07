use crate::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, TryRecvError};
use std::time::Duration;

pub(crate) fn next_session() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Relaxed)
}

pub struct Request<T> {
    pub(crate) cancel: Arc<AtomicBool>,
    pub(crate) reply: Receiver<Result<T, Error>>,
}

impl<T> Request<T> {
    pub fn cancel(&self) {
        self.cancel.store(true, Relaxed);
    }

    pub fn try_result(&self) -> Result<Option<T>, Error> {
        match self.reply.try_recv() {
            Ok(result) => result.map(Some),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(Error::Closed),
        }
    }

    pub fn wait(&self, timeout: Duration) -> Result<Option<T>, Error> {
        match self.reply.recv_timeout(timeout) {
            Ok(result) => result.map(Some),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(Error::Closed),
        }
    }
}

impl<T> Drop for Request<T> {
    fn drop(&mut self) {
        self.cancel();
    }
}
