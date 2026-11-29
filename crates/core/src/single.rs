//! Одна копия плеера на пользователя. Вторая, запущенная поверх (ярлыком, из «Пуска»),
//! просит первую показать окно и выходит: две копии дрались бы за горячую клавишу,
//! трей и медиакнопки.
//!
//! Первая копия ждёт на именованном канале (Windows) или unix-сокете (macOS) в своём
//! потоке; ожидание не тратит процессор.

use std::sync::{Mutex, PoisonError};

use crate::Result;

/// Чем кончилась попытка стать первой копией.
pub enum Claim {
    /// Мы первые: канал слушается.
    First,
    /// Плеер уже работает, ему сказали показать окно. Эту копию надо закрыть.
    AlreadyRunning,
}

type Handler = Box<dyn Fn() + Send>;
static HANDLER: Mutex<Option<Handler>> = Mutex::new(None);

/// Что делать, когда запустили вторую копию. Зовётся из потока канала: только
/// отправить сообщение.
pub fn on_show(f: impl Fn() + Send + 'static) {
    *HANDLER.lock().unwrap_or_else(PoisonError::into_inner) = Some(Box::new(f));
}

fn show() {
    if let Some(f) = &*HANDLER.lock().unwrap_or_else(PoisonError::into_inner) {
        f();
    }
}

/// Занять место первой копии. Звать в самом начале, до окна.
pub fn claim() -> Result<Claim> {
    #[cfg(target_os = "macos")]
    reopen::watch();
    platform::claim()
}

/// Из .app вторую копию macOS не запускает: повторный запуск (Finder, Spotlight,
/// Launchpad) делает активной первую. Без значка в Dock плеер становится активным
/// ещё только сам, показывая окно, или от клика по нему (тогда окно уже на экране и
/// «показать» ничего не делает) — поэтому «стал активным» тоже значит «покажи окно».
#[cfg(target_os = "macos")]
mod reopen {
    use std::ptr::NonNull;

    use block2::RcBlock;
    use objc2_app_kit::NSApplicationDidBecomeActiveNotification;
    use objc2_foundation::{NSNotification, NSNotificationCenter, NSOperationQueue};

    pub fn watch() {
        let block = RcBlock::new(|_: NonNull<NSNotification>| super::show());
        // SAFETY: имя — константа AppKit, очередь — главная. Центр копирует блок и сам
        // держит подписку до конца процесса, возвращённый объект можно не хранить.
        let _ = unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                Some(NSApplicationDidBecomeActiveNotification),
                None,
                Some(&NSOperationQueue::mainQueue()),
                &block,
            )
        };
    }
}

#[cfg(windows)]
mod platform {
    use std::io::Write;

    use windows::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
    use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND};
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_REJECT_REMOTE_CLIENTS,
        PIPE_TYPE_BYTE, PIPE_WAIT,
    };
    use windows::core::HSTRING;

    use super::{Claim, show};
    use crate::{Error, Result};

    /// Свой канал у каждого пользователя: у другого пользователя на той же машине — своя копия.
    fn name() -> String {
        let user: String = std::env::var("USERNAME")
            .unwrap_or_default()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        format!(r"\\.\pipe\{}-{user}", crate::APP_NAME)
    }

    pub fn claim() -> Result<Claim> {
        let name = name();
        // FILE_FLAG_FIRST_PIPE_INSTANCE: если канал уже есть (первая копия работает),
        // создать его не дадут — так и узнаём, что мы вторые.
        // Экземпляр канала один; внутрь приходит только «show», наружу ничего не идёт.
        // SAFETY: обычный вызов с нашей строкой; дескриптор проверяем ниже.
        let pipe = unsafe {
            CreateNamedPipeW(
                &HSTRING::from(&name),
                PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                0,
                16,
                0,
                None,
            )
        };
        if pipe == INVALID_HANDLE_VALUE {
            // Канал не создался — скорее всего, его держит первая копия (код ошибки
            // зависит от того, занят ли он сейчас). Проверяем делом: стучимся к ней.
            return match std::fs::OpenOptions::new().write(true).open(&name) {
                Ok(mut f) => {
                    let _ = f.write_all(b"show");
                    Ok(Claim::AlreadyRunning)
                }
                Err(e) => Err(Error::other(format!("одна копия: канал не создался: {e}"))),
            };
        }
        // Дескриптор как число: сырой указатель нельзя передать в поток.
        let raw = pipe.0 as usize;
        std::thread::Builder::new()
            .name("single".into())
            .spawn(move || {
                let pipe = HANDLE(raw as *mut _);
                loop {
                    // Ждём, пока подключится вторая копия. Ошибка «уже подключён» — тоже подключение.
                    // SAFETY: канал живёт до конца процесса.
                    let _ = unsafe { ConnectNamedPipe(pipe, None) };
                    show();
                    // SAFETY: тот же канал.
                    let _ = unsafe { DisconnectNamedPipe(pipe) };
                }
            })?;
        Ok(Claim::First)
    }
}

#[cfg(unix)]
mod platform {
    use std::io::Write;
    use std::os::unix::net::{UnixListener, UnixStream};

    use super::{Claim, show};
    use crate::Result;

    pub fn claim() -> Result<Claim> {
        let path = crate::config::dir().join(format!("{}.sock", crate::APP_NAME));
        if let Ok(mut s) = UnixStream::connect(&path) {
            let _ = s.write_all(b"show");
            return Ok(Claim::AlreadyRunning);
        }
        // Файл остался от упавшей копии: никто не слушает — убираем.
        let _ = std::fs::remove_file(&path);
        std::fs::create_dir_all(crate::config::dir())?;
        let listener = UnixListener::bind(&path)?;
        std::thread::Builder::new()
            .name("single".into())
            .spawn(move || {
                for _ in listener.incoming().flatten() {
                    show();
                }
            })?;
        Ok(Claim::First)
    }
}
