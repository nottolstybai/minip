//! Мост между контроллером ядра и gpui.
//!
//! Контроллер сам ничего не делает: входы ему передаёт `Host`, а последствия
//! забирает и исполняет — фоновые работы в фоновых потоках gpui, таймеры — его же
//! таймерами. Результаты возвращаются входами через один канал.
//!
//! Что изменилось, уходит событием [`Changed`]: каждая часть карточки подписана
//! на него и перерисовывается только по своим флагам.

use std::ffi::c_void;
use std::sync::Arc;
use std::time::Duration;

use futures::StreamExt as _;
use futures::channel::mpsc::{self, UnboundedSender};
use gpui_kit::{AppContext as _, Context, EventEmitter, Subscription, Task};
use minip_core::audio::Player;
use minip_core::auth;
use minip_core::config::{self, Settings};
use minip_core::controller::{
    self, Boot, Changes, Command, ConfigStore, Controller, Effects, Input, Sink, Timer,
};
use minip_core::media::MediaControls;

/// Сторона обложки для медиапанели системы, пиксели.
const MEDIA_COVER: u32 = 200;

/// Что изменилось в плеере с прошлого раза.
pub struct Changed(pub Changes);

pub struct Host {
    ctl: Controller,
    /// Буферы последствий: живут между выдачами, память не выделяется заново.
    fx: Effects,
    /// Входы контроллеру: результаты работ, таймеры, звук, медиапанель.
    tx: UnboundedSender<Input>,
    media: Option<MediaControls>,
    /// Таймер сохранения громкости и перемешивания, который ещё не сработал: при
    /// выходе настройки сохраняются сразу.
    unsaved: Option<Timer>,
    _inputs: Task<()>,
    _quit: Subscription,
}

impl EventEmitter<Changed> for Host {}

impl Host {
    pub fn new(settings: &Settings, visible: bool, cx: &mut Context<Self>) -> Self {
        let (tx, mut rx) = mpsc::unbounded::<Input>();
        let signals = tx.clone();
        // Зовётся из потоков звука: только положить сообщение в канал.
        let sink: Sink = Arc::new(move |s| {
            let _ = signals.unbounded_send(Input::Signal(s));
        });
        let ctl = Controller::new(
            Boot {
                token: config::load_token(),
                volume: settings.volume(),
                shuffle: settings.shuffle(),
                visible,
                seed: controller::seed(),
                now: auth::unix_now(),
            },
            Box::new(ConfigStore::new(settings.clone())),
            Player::new,
            sink,
        );
        let inputs = cx.spawn(async move |this, cx| {
            while let Some(input) = rx.next().await {
                if this.update(cx, |host, cx| host.apply(input, cx)).is_err() {
                    break;
                }
            }
        });
        // Выход любым путём (трей, Alt+F4, завершение сеанса): не потерять настройки.
        let quit = cx.on_app_quit(|host, _| {
            host.shutdown();
            async {}
        });
        let mut host = Self {
            ctl,
            fx: Effects::default(),
            tx,
            media: None,
            unsaved: None,
            _inputs: inputs,
            _quit: quit,
        };
        host.pump(cx);
        host
    }

    /// Состояние плеера. Менять его — только командами ([`Host::command`]).
    pub fn ctl(&self) -> &Controller {
        &self.ctl
    }

    pub fn command(&mut self, command: Command, cx: &mut Context<Self>) {
        self.apply(Input::Cmd(command), cx);
    }

    fn apply(&mut self, input: Input, cx: &mut Context<Self>) {
        if let Input::Timer(t) = &input
            && self.unsaved == Some(*t)
        {
            self.unsaved = None;
        }
        self.ctl.apply(input);
        self.pump(cx);
    }

    /// Исполнить то, что контроллер накопил: работы, таймеры, лог, изменения.
    fn pump(&mut self, cx: &mut Context<Self>) {
        self.ctl.flush(&mut self.fx);
        for job in self.fx.jobs.drain(..) {
            let tx = self.tx.clone();
            cx.background_spawn(async move {
                let _ = tx.unbounded_send(Input::Done(job.run()));
            })
            .detach();
        }
        for (delay, timer) in self.fx.timers.drain(..) {
            if matches!(timer, Timer::SaveSettings(_)) {
                self.unsaved = Some(timer);
            }
            let tx = self.tx.clone();
            let wait = cx.background_executor().timer(delay);
            cx.background_spawn(async move {
                wait.await;
                let _ = tx.unbounded_send(Input::Timer(timer));
            })
            .detach();
        }
        for e in self.fx.log.drain(..) {
            eprintln!("minip: {e}");
        }
        let changed = self.fx.changed;
        if changed.is_empty() {
            return;
        }
        self.tell_media(changed);
        cx.emit(Changed(changed));
    }

    /// Подключить медиапанель системы. На Windows ей нужно окно, поэтому — после
    /// его создания.
    pub fn attach_media(&mut self, window: Option<*mut c_void>) {
        let tx = self.tx.clone();
        // Зовётся из потока системы: только положить команду в канал.
        let controls = MediaControls::new(window, move |e| {
            let _ = tx.unbounded_send(Input::Cmd(e.into()));
        });
        match controls {
            Ok(m) => {
                self.media = Some(m);
                self.tell_media(Changes::MEDIA_TRACK);
            }
            Err(e) => eprintln!("minip: {e}"),
        }
    }

    /// Сказать медиапанели о новом треке и состоянии игры (по флагам `MEDIA_*`);
    /// трека нет — очистить её.
    fn tell_media(&mut self, changed: Changes) {
        if !changed.intersects(Changes::MEDIA_TRACK | Changes::MEDIA_PLAYBACK) {
            return;
        }
        let Some(media) = &mut self.media else { return };
        let told = match self.ctl.media() {
            None => media.clear(),
            Some(m) => {
                let track = if changed.contains(Changes::MEDIA_TRACK) {
                    media.set_track(
                        &m.track.title,
                        &m.track.artists_line(),
                        m.track.cover_url(MEDIA_COVER).as_deref(),
                        Duration::from_millis(m.track.duration_ms),
                    )
                } else {
                    Ok(())
                };
                track.and_then(|()| media.set_playback(m.playing, Some(m.position)))
            }
        };
        if let Err(e) = told {
            eprintln!("minip: {e}");
        }
    }

    /// Перед выходом: сохранить то, что ждало таймера.
    fn shutdown(&mut self) {
        if let Some(t) = self.unsaved.take() {
            self.ctl.apply(Input::Timer(t));
            self.ctl.flush(&mut self.fx);
            for e in self.fx.log.drain(..) {
                eprintln!("minip: {e}");
            }
        }
    }
}
