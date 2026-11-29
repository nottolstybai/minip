//! Карточка: окно плеера и всё, что с ним происходит, — показать, спрятать,
//! закрепить, трей, глобальные сочетания, второй запуск.
//!
//! Сама карточка почти ничего не рисует: её `render` выполняется на каждом кадре
//! любой из частей (так устроен gpui), поэтому в нём только раскладка кэшированных
//! частей. Клавиши слушает строка ввода, состояние плеера показывают части.

use std::time::{Duration, Instant};

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use minip_core::config::{self, Settings};
use minip_core::controller::{Changes, Command};
use minip_core::hotkey::{Action as HotkeyAction, Hotkeys};
use minip_core::single;
use minip_core::tray::{Tray, TrayAction};

use crate::host::{Changed, Host};
use crate::look::{self, FONT, LINE, Look, TEXT, VIZ_GAP, VIZ_HEIGHT, VIZ_INSET};
use crate::views::hero::{self, Hero};
use crate::views::line::Line;
use crate::views::title::Title;
use crate::views::toast::Toast;
use crate::views::viz::Viz;
use crate::{Start, platform};

/// Клик по иконке трея сначала забирает фокус у окна (оно прячется), потом приходит
/// сам клик: его нельзя считать «показать».
const BLUR_CLICK: Duration = Duration::from_millis(400);

/// События не из окна. Приходят из потоков системы, в окно попадают через канал.
enum Outside {
    Hotkey(HotkeyAction),
    Tray(TrayAction),
    /// Плеер запустили второй раз: показать уже работающий.
    AnotherLaunch,
}

/// Смена цветов между треками: от прежнего вида к новому.
struct Fade {
    from: Look,
    to: Look,
    since: Instant,
}

pub struct Card {
    host: Entity<Host>,
    hero: Entity<Hero>,
    title: Entity<Title>,
    viz: Entity<Viz>,
    toast: Entity<Toast>,
    line: Entity<Line>,
    input: Entity<InputState>,
    settings: Settings,
    visible: bool,
    pinned: bool,
    fade: Option<Fade>,
    blur_hidden_at: Option<Instant>,
    hotkeys: Option<Hotkeys>,
    tray: Option<Tray>,
    _subscriptions: Vec<Subscription>,
    _outside: Task<()>,
}

impl Card {
    pub fn new(
        start: Start,
        settings: Settings,
        host: Entity<Host>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        platform::style(window);
        if let Some(at) = settings.window {
            platform::place(window, at);
        }
        let pinned = start.pinned || settings.pinned();

        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Поиск"));
        let this = cx.weak_entity();
        let line = cx.new(|_| Line::new(this, input.clone()));
        let viz = cx.new(|cx| Viz::new(host.clone(), start.fps, window, cx));
        let hero = cx.new(|cx| Hero::new(host.clone(), &viz, pinned, window, cx));
        let title = cx.new(|cx| Title::new(host.clone(), &viz, title_room(pinned), cx));
        let toast = cx.new(Toast::new);

        let subscriptions = vec![
            cx.subscribe_in(
                &input,
                window,
                |card, input, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        let query = input.read(cx).text().to_string();
                        card.command(Command::SetQuery(query), cx);
                    }
                    InputEvent::PressEnter { .. } => card.enter(window, cx),
                    _ => {}
                },
            ),
            cx.subscribe_in(&host, window, |card, _, event: &Changed, window, cx| {
                card.changed(event.0, window, cx)
            }),
            // Как Spotlight: ушёл в другое окно — карточка прячется. Не прячется
            // закреплённая и экран входа: код вводят в браузере.
            cx.observe_window_activation(window, |card, window, cx| {
                if !window.is_window_active()
                    && card.visible
                    && !card.pinned
                    && card.host.read(cx).ctl().signed_in()
                {
                    card.blur_hidden_at = Some(Instant::now());
                    card.hide(window, cx);
                }
            }),
        ];

        let (tx, mut rx) = mpsc::unbounded();
        let hotkeys = register_hotkeys(&settings);
        if let Some(h) = &hotkeys {
            let tx = tx.clone();
            h.on_press(move |a| {
                let _ = tx.unbounded_send(Outside::Hotkey(a));
            });
        }
        let tray = match Tray::new() {
            Ok(t) => {
                let tx = tx.clone();
                t.on_action(move |a| {
                    let _ = tx.unbounded_send(Outside::Tray(a));
                });
                Some(t)
            }
            Err(e) => {
                eprintln!("minip: {e}");
                None
            }
        };
        single::on_show(move || {
            let _ = tx.unbounded_send(Outside::AnotherLaunch);
        });
        let outside = cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = rx.next().await {
                let handled =
                    this.update_in(cx, |card, window, cx| card.outside(event, window, cx));
                if handled.is_err() {
                    break;
                }
            }
        });

        host.update(cx, |host, _| host.attach_media(platform::handle(window)));
        // Alt+F4: спрятать, если есть откуда вернуть, иначе выйти.
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |card, cx| card.close_requested(window, cx))
                .unwrap_or(true)
        });

        let visible = !start.hidden;
        if visible {
            // Окно создано невидимым, чтобы не мелькнуть не на своём месте.
            if start.inactive {
                cx.defer_in(window, |_, window, _| platform::show_inactive(window));
            } else {
                cx.defer_in(window, Self::reveal);
            }
        }
        if start.wave {
            host.update(cx, |host, cx| host.command(Command::StartWave, cx));
        }
        let mut card = Self {
            host,
            hero,
            title,
            viz,
            toast,
            line,
            input,
            settings,
            visible,
            pinned,
            fade: None,
            blur_hidden_at: None,
            hotkeys,
            tray,
            _subscriptions: subscriptions,
            _outside: outside,
        };
        // Обложка могла прийти раньше окна: цвета — сразу её.
        card.recolor(window, cx);
        card
    }

    pub fn command(&mut self, command: Command, cx: &mut Context<Self>) {
        self.host.update(cx, |host, cx| host.command(command, cx));
    }

    fn changed(&mut self, changed: Changes, window: &mut Window, cx: &mut Context<Self>) {
        // Новый код входа — сразу в буфер обмена: останется вставить его на сайте.
        if changed.contains(Changes::CODE_ISSUED)
            && let Some(code) = &self.host.read(cx).ctl().login().code
        {
            cx.write_to_clipboard(ClipboardItem::new_string(code.user_code.clone()));
        }
        if changed.contains(Changes::COVER) {
            self.recolor(window, cx);
        }
        if changed.contains(Changes::VOLUME) {
            let level = self.host.read(cx).ctl().volume();
            self.toast.update(cx, |toast, cx| toast.volume(level, cx));
        }
        if changed.contains(Changes::SHUFFLE) {
            let text = if self.host.read(cx).ctl().shuffle() {
                "Вперемешку"
            } else {
                "По порядку"
            };
            self.toast.update(cx, |toast, cx| toast.say(text, cx));
        }
    }

    // ——— Цвета ———

    /// Обложка сменилась: плавно перейти к её цветам.
    fn recolor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let to = match self.host.read(cx).ctl().cover() {
            Some(cover) => Look::from_palette(&cover.palette),
            None => Look::default(),
        };
        let now = cx.global::<Look>();
        if self.fade.as_ref().map_or(now, |f| &f.to) == &to {
            return;
        }
        // У спрятанного окна кадров нет: цвета меняются сразу.
        if !self.visible {
            self.fade = None;
            cx.set_global(to);
            cx.notify();
            return;
        }
        let running = self.fade.is_some();
        self.fade = Some(Fade {
            from: now.clone(),
            to,
            since: Instant::now(),
        });
        if !running {
            cx.on_next_frame(window, Self::fade_step);
        }
    }

    /// Кадр смены цветов. Идут только те 0,3 секунды, что длится смена.
    fn fade_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(fade) = &self.fade else { return };
        let t = fade.since.elapsed().as_secs_f32() / look::FADE;
        let look = if t >= 1.0 {
            fade.to.clone()
        } else {
            fade.from.mix(&fade.to, look::smoothstep(t))
        };
        // Части, которые красятся этими цветами, следят за ними сами.
        cx.set_global(look);
        cx.notify();
        if t >= 1.0 {
            self.fade = None;
        } else {
            cx.on_next_frame(window, Self::fade_step);
        }
    }

    // ——— Клавиши ———

    /// Пробел: пауза или игра, пока строка пуста; иначе это просто пробел в запросе.
    pub fn space(&mut self, cx: &mut Context<Self>) {
        if self.input.read(cx).text().len() == 0 {
            self.command(Command::Toggle, cx);
        } else {
            cx.propagate();
        }
    }

    /// Enter: на экране входа — открыть сайт; в поиске — играть первый результат.
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ctl = self.host.read(cx).ctl();
        if !ctl.signed_in() {
            match &ctl.login().code {
                Some(code) => cx.open_url(&code.verification_url),
                None => self.command(Command::RequestCode, cx),
            }
            return;
        }
        let search = ctl.search();
        if search.query.is_empty() {
            return;
        }
        if search.searching || search.results.is_empty() {
            self.command(Command::SearchNow, cx);
        } else {
            self.command(Command::PlayResult(0), cx);
            // Трек выбран: строка снова пустая, пробел — снова пауза.
            self.input.update(cx, |input, cx| input.clean(window, cx));
        }
    }

    /// Esc: сначала очистить строку, потом спрятать окно.
    pub fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.read(cx).text().len() == 0 {
            self.hide(window, cx);
        } else {
            self.input.update(cx, |input, cx| input.clean(window, cx));
        }
    }

    pub fn toggle_shuffle(&mut self, cx: &mut Context<Self>) {
        if self.host.read(cx).ctl().can_shuffle() {
            self.command(Command::ToggleShuffle, cx);
        } else {
            self.toast.update(cx, |toast, cx| {
                toast.say("Волна и так подбирается на ходу", cx)
            });
        }
    }

    pub fn toggle_pin(&mut self, cx: &mut Context<Self>) {
        self.pinned = !self.pinned;
        let pinned = self.pinned;
        self.settings.pinned = Some(pinned);
        self.save(|s| s.pinned = Some(pinned));
        self.hero.update(cx, |hero, cx| hero.set_pinned(pinned, cx));
        // Булавка занимает конец строки названия: названию остаётся меньше места.
        self.title
            .update(cx, |title, cx| title.set_room(title_room(pinned), cx));
        cx.notify();
    }

    // ——— Окно ———

    /// Показать окно, созданное невидимым, или спрятанное.
    fn reveal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        platform::show(window);
        window.activate_window();
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reveal(window, cx);
        if !self.visible {
            self.visible = true;
            self.command(Command::SetVisible(true), cx);
        }
    }

    fn hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.visible || !self.can_hide() {
            return;
        }
        self.visible = false;
        self.remember_place(window);
        platform::hide(window);
        self.command(Command::SetVisible(false), cx);
    }

    /// Прятать можно, только если есть чем вернуть: трей или сочетание.
    fn can_hide(&self) -> bool {
        self.tray.is_some()
            || self
                .hotkeys
                .as_ref()
                .is_some_and(|h| h.is_set(HotkeyAction::ToggleWindow))
    }

    fn outside(&mut self, event: Outside, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            // Закреплённое окно не в фокусе: сочетание возвращает ему фокус, а не прячет.
            Outside::Hotkey(HotkeyAction::ToggleWindow)
                if self.visible && !window.is_window_active() =>
            {
                self.show(window, cx)
            }
            Outside::Hotkey(HotkeyAction::ToggleWindow) if self.visible => self.hide(window, cx),
            Outside::Hotkey(HotkeyAction::ToggleWindow) => self.show(window, cx),
            Outside::Hotkey(HotkeyAction::PlayPause) => self.command(Command::Toggle, cx),
            Outside::Hotkey(HotkeyAction::Next) => self.command(Command::Next, cx),
            Outside::Hotkey(HotkeyAction::Previous) => self.command(Command::Prev, cx),
            Outside::Tray(TrayAction::Toggle)
                if !self.visible
                    && self
                        .blur_hidden_at
                        .is_some_and(|t| t.elapsed() < BLUR_CLICK) => {}
            Outside::Tray(TrayAction::Toggle) if self.visible => self.hide(window, cx),
            Outside::Tray(TrayAction::Toggle | TrayAction::Show | TrayAction::Settings)
            | Outside::AnotherLaunch => self.show(window, cx),
            Outside::Tray(TrayAction::Quit) => self.quit(window, cx),
        }
    }

    /// Окно просят закрыть (Alt+F4). Отвечает, закрывать ли его на самом деле.
    fn close_requested(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.tray.is_some() && self.host.read(cx).ctl().signed_in() {
            self.hide(window, cx);
            false
        } else {
            self.quit(window, cx);
            true
        }
    }

    fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.visible {
            self.remember_place(window);
        }
        // Несохранённые громкость и перемешивание допишет Host: он слушает выход.
        cx.quit();
    }

    /// Запомнить, где окно стоит: в следующий раз оно откроется там же.
    fn remember_place(&mut self, window: &Window) {
        if let Some(at) = platform::position(window)
            && self.settings.window != Some(at)
        {
            self.settings.window = Some(at);
            self.save(|s| s.window = Some(at));
        }
    }

    fn save(&self, change: impl Fn(&mut Settings)) {
        if let Err(e) = config::update_settings(&self.settings, change) {
            eprintln!("minip: {e}");
        }
    }
}

/// Сколько места в строке шапки достаётся названию: от обложки до края карточки,
/// а у закреплённого окна — до булавки.
fn title_room(pinned: bool) -> f32 {
    let room = look::WIDTH - 2.0 * hero::PAD - hero::COVER - hero::GAP;
    if pinned { room - hero::PIN_ROOM } else { room }
}

/// Зарегистрировать глобальные сочетания из настроек. Занятое другой программой
/// сочетание — не повод не запускаться: оно просто не сработает.
fn register_hotkeys(settings: &Settings) -> Option<Hotkeys> {
    let mut hotkeys = match Hotkeys::new() {
        Ok(h) => h,
        Err(e) => {
            eprintln!("minip: {e}");
            return None;
        }
    };
    for action in HotkeyAction::ALL {
        if let Err(e) = hotkeys.set(action, settings.hotkey(action)) {
            eprintln!("minip: {e}");
        }
    }
    Some(hotkeys)
}

impl Render for Card {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // У каждой части — точный размер: без него gpui не может её кэшировать.
        let viz_bottom = LINE + VIZ_GAP;
        // Название — в строке шапки справа от обложки, отдельной частью: оно движется.
        let title = StyleRefinement::default()
            .absolute()
            .left(px(hero::PAD + hero::COVER + hero::GAP))
            .top(px(hero::PAD))
            .w(px(title_room(self.pinned)))
            .h(px(hero::TITLE_HEIGHT));
        // Подсказка — поверх нижних рядов визуализатора, над шкалой трека.
        let toast = StyleRefinement::default()
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(viz_bottom + 8.))
            .h(px(28.));
        let top = StyleRefinement::default()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom(px(viz_bottom + VIZ_HEIGHT));
        let viz = StyleRefinement::default()
            .absolute()
            .left(px(VIZ_INSET))
            .right(px(VIZ_INSET))
            .bottom(px(viz_bottom))
            .h(px(VIZ_HEIGHT));
        let bottom = StyleRefinement::default()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(px(LINE));
        div()
            .size_full()
            .relative()
            .bg(cx.global::<Look>().bg)
            .text_color(TEXT)
            .font_family(FONT)
            .child(self.viz.clone().cached(viz))
            .child(self.hero.clone().cached(top))
            .child(self.title.clone().cached(title))
            .child(self.toast.clone().cached(toast))
            .child(self.line.clone().cached(bottom))
    }
}
