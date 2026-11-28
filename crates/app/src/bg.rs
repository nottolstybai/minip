//! Мост между блокирующим ядром и iced.

use std::sync::{Arc, Mutex};

use iced::futures::channel::oneshot;
use yminip_core::{Error, Result};

/// Выполнить блокирующую работу ядра в отдельном потоке и дождаться результата.
pub fn run<T: Send + 'static>(
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> impl Future<Output = Result<T>> {
    let (tx, rx) = oneshot::channel();
    let spawned = std::thread::Builder::new()
        .name("bg".into())
        .spawn(move || {
            let _ = tx.send(f());
        });
    async move {
        spawned.map_err(|e| Error::other(format!("поток: {e}")))?;
        rx.await
            .unwrap_or_else(|_| Err(Error::other("фоновая задача упала")))
    }
}

/// Значение, которое нельзя клонировать, внутри сообщения iced (сообщения обязаны
/// быть Clone). Забирается один раз.
pub struct Slot<T>(Arc<Mutex<Option<T>>>);

impl<T> Slot<T> {
    pub fn new(value: T) -> Self {
        Self(Arc::new(Mutex::new(Some(value))))
    }

    pub fn take(&self) -> Option<T> {
        self.0.lock().ok()?.take()
    }
}

impl<T> Clone for Slot<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
