//! Мост между блокирующим ядром и iced.

use std::sync::{Arc, Mutex};

use iced::futures::channel::oneshot;
use iced::futures::executor::ThreadPool;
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

/// Исполнитель iced на одном потоке. Пул по умолчанию заводит поток на каждое ядро
/// (16 спящих потоков), а нашим задачам нечего делать параллельно: вся блокирующая
/// работа идёт в [`run`], исполнитель только ждёт её результатов.
pub struct Executor(ThreadPool);

impl iced::Executor for Executor {
    fn new() -> std::result::Result<Self, iced::futures::io::Error> {
        ThreadPool::builder()
            .pool_size(1)
            .name_prefix("iced")
            .create()
            .map(Self)
    }

    fn spawn(&self, future: impl Future<Output = ()> + Send + 'static) {
        self.0.spawn_ok(future);
    }

    fn block_on<T>(&self, future: impl Future<Output = T>) -> T {
        iced::futures::executor::block_on(future)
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
