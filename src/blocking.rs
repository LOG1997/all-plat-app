//! A tiny "run on a background thread and await" helper.
//!
//! The nsh engine runs a single-threaded executor on the UI thread; a
//! blocking `TcpStream::connect` would stall the UI. This module runs a
//! closure on a `std::thread` and completes a future when it finishes,
//! waking the engine's executor through the future's `Waker`.
//!
//! Web/Wasm has no `std::thread`: the helper is a compile-error there by
//! design, and the adapter routes probes through the backend instead.

#[cfg(not(target_arch = "wasm32"))]
use std::future::Future;
#[cfg(not(target_arch = "wasm32"))]
use std::pin::Pin;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::{Arc, Mutex};
#[cfg(not(target_arch = "wasm32"))]
use std::task::{Context, Poll, Waker};

/// Runs `f` on a background thread, awaiting its result on the engine
/// thread.
#[cfg(not(target_arch = "wasm32"))]
pub fn run_blocking<T, F>(f: F) -> Blocking<T>
where
    T: Send + 'static,
    F: FnOnce() -> T + Send + 'static,
{
    let shared = Arc::new(Mutex::new(Shared {
        value: None,
        waker: None,
    }));
    let worker = Arc::clone(&shared);
    std::thread::spawn(move || {
        let result = f();
        let waker = {
            let mut shared = worker.lock().expect("blocking future lock");
            shared.value = Some(result);
            shared.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    });
    Blocking(shared)
}

#[cfg(not(target_arch = "wasm32"))]
struct Shared<T> {
    value: Option<T>,
    waker: Option<Waker>,
}

/// The result of [`run_blocking`]: await it on the engine thread.
#[cfg(not(target_arch = "wasm32"))]
pub struct Blocking<T>(Arc<Mutex<Shared<T>>>);

#[cfg(not(target_arch = "wasm32"))]
impl<T> Future for Blocking<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        let mut shared = self.0.lock().expect("blocking future lock");
        match shared.value.take() {
            Some(value) => Poll::Ready(value),
            None => {
                shared.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(not(target_arch = "wasm32"))]
    fn runs_on_a_thread() {
        use std::future::Future;
        use std::pin::pin;

        // Drive the future by polling until the worker thread completes it.
        let future = run_blocking(|| 42);
        let mut future = pin!(future);
        let result = loop {
            let waker = std::task::Waker::noop();
            let mut cx = std::task::Context::from_waker(waker);
            if let Poll::Ready(v) = future.as_mut().poll(&mut cx) {
                break v;
            }
            std::thread::yield_now();
        };
        assert_eq!(result, 42);
    }
}
