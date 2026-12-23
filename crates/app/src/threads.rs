//! `std::thread` for work that is done once and off the window's thread. In a browser there is no other thread: it is
//! done when the current turn of the page's loop ends, so nothing that waits or goes round can come through here.

#[cfg(not(target_arch = "wasm32"))]
pub use std::thread::{Builder, spawn};

#[cfg(target_arch = "wasm32")]
pub use browser::{Builder, spawn};

#[cfg(target_arch = "wasm32")]
mod browser {
    pub fn spawn(f: impl FnOnce() + 'static) {
        crate::web::after(web_time::Duration::ZERO, f);
    }

    pub struct Builder;

    impl Builder {
        pub fn new() -> Self {
            Self
        }
        pub fn name(self, _: String) -> Self {
            self
        }
        pub fn spawn(self, f: impl FnOnce() + 'static) -> std::io::Result<()> {
            spawn(f);
            Ok(())
        }
    }
}

/// The channel an answer comes back through (`std::sync::mpsc`).
#[cfg(not(target_arch = "wasm32"))]
pub use std::sync::mpsc::{Receiver, channel};

/// In a browser whoever waits would keep the answer from ever coming, and std's clock does not exist: it is there
/// already, or it is late.
#[cfg(target_arch = "wasm32")]
pub struct Receiver<T>(std::sync::mpsc::Receiver<T>);

#[cfg(target_arch = "wasm32")]
pub fn channel<T>() -> (std::sync::mpsc::Sender<T>, Receiver<T>) {
    let (tx, rx) = std::sync::mpsc::channel();
    (tx, Receiver(rx))
}

#[cfg(target_arch = "wasm32")]
impl<T> Receiver<T> {
    pub fn try_recv(&self) -> Result<T, std::sync::mpsc::TryRecvError> {
        self.0.try_recv()
    }

    pub fn try_iter(&self) -> std::sync::mpsc::TryIter<'_, T> {
        self.0.try_iter()
    }

    pub fn recv(&self) -> Result<T, std::sync::mpsc::RecvError> {
        self.0.try_recv().map_err(|_| std::sync::mpsc::RecvError)
    }

    pub fn recv_timeout(&self, _: web_time::Duration) -> Result<T, std::sync::mpsc::RecvTimeoutError> {
        self.0.try_recv().map_err(|e| match e {
            std::sync::mpsc::TryRecvError::Empty => std::sync::mpsc::RecvTimeoutError::Timeout,
            std::sync::mpsc::TryRecvError::Disconnected => std::sync::mpsc::RecvTimeoutError::Disconnected,
        })
    }
}
