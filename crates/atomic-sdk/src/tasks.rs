//! Things that take a while, for `async` code. Each copy of a plugin has its own little executor, which the
//! server moves on whenever an operation is done.

use crate::rt::ask;
use crate::{Error, Result, TransferError};
use atomic_plugin_api::Request;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};

type Task = Pin<Box<dyn Future<Output = ()>>>;

#[derive(Default)]
struct Waiting {
    result: Option<Result<Value>>,
    waker: Option<Waker>,
}

thread_local! {
    static TASKS: RefCell<BTreeMap<u64, Task>> = RefCell::default();
    static NEXT: Cell<u64> = const { Cell::new(0) };
    static OPERATIONS: RefCell<BTreeMap<u64, Waiting>> = RefCell::default();
}

/// Tasks that can go on. Wakers have to be `Send`, even though nothing here ever leaves its thread.
static READY: Mutex<VecDeque<u64>> = Mutex::new(VecDeque::new());

struct Awake(u64);

impl Wake for Awake {
    fn wake(self: Arc<Self>) {
        READY.lock().expect("one thread").push_back(self.0);
    }
}

/// Run something that waits for operations, such as a transfer. It starts as soon as the current handler is
/// done and goes on whenever what it waits for is there. It ends unfinished when the Instance falls asleep.
pub fn spawn(task: impl Future<Output = ()> + 'static) {
    let id = NEXT.with(|n| n.replace(n.get() + 1));
    TASKS.with(|t| t.borrow_mut().insert(id, Box::pin(task)));
    READY.lock().expect("one thread").push_back(id);
}

/// Move every task on that can.
pub(crate) fn run() {
    loop {
        let Some(id) = READY.lock().expect("one thread").pop_front() else { return };
        // Not borrowed while it runs: it may start others.
        let Some(mut task) = TASKS.with(|t| t.borrow_mut().remove(&id)) else { continue };
        let waker = Waker::from(Arc::new(Awake(id)));
        if task.as_mut().poll(&mut Context::from_waker(&waker)).is_pending() {
            TASKS.with(|t| t.borrow_mut().insert(id, task));
        }
    }
}

pub(crate) fn complete(op: u64, result: Result<Value>) {
    OPERATIONS.with(|all| {
        // Nobody waits for it when the operation was dropped.
        if let Some(waiting) = all.borrow_mut().get_mut(&op) {
            waiting.result = Some(result);
            if let Some(waker) = waiting.waker.take() {
                waker.wake();
            }
        }
    });
}

/// Something under way. It began when it was made; `.await` it to get the result, or drop it to not care.
pub struct Operation<T, E = Error> {
    op: Result<u64>,
    types: PhantomData<fn() -> (T, E)>,
}

impl<T, E> Operation<T, E> {
    pub(crate) fn start(request: &Request) -> Self {
        let op = ask::<u64>(request);
        if let Ok(op) = op {
            OPERATIONS.with(|all| all.borrow_mut().insert(op, Waiting::default()));
        }
        Self { op, types: PhantomData }
    }

    pub(crate) fn failed(error: Error) -> Self {
        Self { op: Err(error), types: PhantomData }
    }
}

impl<T, E> Drop for Operation<T, E> {
    fn drop(&mut self) {
        if let Ok(op) = self.op {
            OPERATIONS.with(|all| all.borrow_mut().remove(&op));
        }
    }
}

/// How an operation reads its result from what the server says.
pub trait Failure: Sized {
    fn of(error: Error) -> Self;
}

impl Failure for Error {
    fn of(error: Error) -> Self {
        error
    }
}

impl Failure for TransferError {
    /// The server puts the reason into the message.
    fn of(error: Error) -> Self {
        serde_json::from_value(Value::String(error.message)).unwrap_or(TransferError::Unavailable)
    }
}

impl<T: DeserializeOwned, E: Failure> Future for Operation<T, E> {
    type Output = Result<T, E>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let op = match &self.op {
            Ok(op) => *op,
            Err(e) => return Poll::Ready(Err(E::of(e.clone()))),
        };
        let result = OPERATIONS.with(|all| {
            let mut all = all.borrow_mut();
            let waiting = all.entry(op).or_default();
            if waiting.result.is_none() {
                waiting.waker = Some(cx.waker().clone());
            }
            waiting.result.take()
        });
        match result {
            None => Poll::Pending,
            Some(result) => Poll::Ready(
                result.and_then(|value| Ok(serde_json::from_value(value)?)).map_err(E::of),
            ),
        }
    }
}

/// Wait for some ticks: `wait(20).await` is a second.
pub async fn wait(ticks: u32) {
    let operation: Operation<Value> = Operation::start(&Request::Wait { ticks });
    let _ = operation.await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn tasks_go_on_when_their_operation_is_done() {
        let log = Rc::new(RefCell::new(Vec::new()));
        let make = |op: u64| {
            OPERATIONS.with(|all| all.borrow_mut().insert(op, Waiting::default()));
            Operation::<i32> { op: Ok(op), types: PhantomData }
        };
        let (a, b) = (make(7), make(8));
        let said = log.clone();
        spawn(async move {
            said.borrow_mut().push("begin".to_string());
            let x = a.await.unwrap();
            let y = b.await;
            said.borrow_mut().push(format!("{x} {}", y.unwrap_err()));
        });
        assert!(log.borrow().is_empty());
        run();
        assert_eq!(log.borrow().len(), 1);
        complete(8, Err(Error::new(crate::ErrorCode::Busy, "no")));
        run();
        assert_eq!(log.borrow().len(), 1);
        complete(7, Ok(5.into()));
        run();
        assert_eq!(log.borrow()[1], "5 no");
        assert!(TASKS.with(|t| t.borrow().is_empty()));
        assert!(OPERATIONS.with(|t| t.borrow().is_empty()));
    }

    #[test]
    fn transfer_errors_keep_their_reason() {
        let full = Error::new(crate::ErrorCode::Failed, "full");
        assert_eq!(TransferError::of(full), TransferError::Full);
        assert_eq!(TransferError::of(Error::new(crate::ErrorCode::Gone, "??")), TransferError::Unavailable);
    }
}
