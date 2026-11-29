//! Карточка: окно плеера и всё, что с ним происходит, — показать, спрятать,
//! закрепить, трей, глобальные сочетания, второй запуск.
//!
//! Сама карточка почти ничего не рисует: её `render` выполняется на каждом кадре
//! любой из частей (так устроен gpui), поэтому в нём только раскладка кэшированных
//! частей. Клавиши слушает строка ввода, состояние плеера показывают части.

mod palette;

use std::time::{Duration, Instant};

use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use minip_core::config::{self, Settings};
use minip_core::controller::{Changes, Command, LyricsState, Source};
use minip_core::hotkey::{Action as HotkeyAction, Hotkeys};
use minip_core::model::Track;
use minip_core::single;
use minip_core::tray::{Tray, TrayAction};
use minip_core::visual::EffectKind;

use crate::bindings::Bindings;
use crate::host::{Changed, Host};
use crate::icons;
use crate::look::{self, FONT, LINE, Look, TEXT, VIZ_GAP, VIZ_HEIGHT, VIZ_INSET};
use crate::views::glow::Glow;
use crate::views::hero::{self, Hero};
use crate::views::line::{self, Line};
use crate::views::list::{Item, List, Picked, Row};
use crate::views::login::Login;
use crate::views::lyrics::Lyrics;
use crate::views::title::Title;
use crate::views::toast::Toast;
use crate::views::viz::{self, Viz};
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

/// Что карточка показывает над строкой ввода.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    /// Шапка и визуализатор.
    Player,
    /// «Твоё»: открыто по ↓ в пустой строке.
    Own,
    /// Результаты поиска: в строке что-то напечатано.
    Search,
    /// Палитра команд (Ctrl+K): строка ввода ищет по командам.
    Palette,
}

/// Что из «своего» стоит за строкой списка: что делать, когда её выбрали.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Own {
    Wave,
    Liked,
    /// Плейлист с этим номером в `ctl.own().playlists`.
    Playlist(usize),
}

/// Изменения плеера, от которых меняется список.
fn list_changes() -> Changes {
    Changes::SEARCH
        | Changes::QUEUE
        | Changes::PLAYBACK
        | Changes::WAVE
        | Changes::SHUFFLE
        | Changes::ACCOUNT
        | Changes::LIKES
        | Changes::OWN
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
    /// Свечение фона цветами обложки.
    glow: Entity<Glow>,
    title: Entity<Title>,
    /// Текст песни на месте шапки.
    lyrics: Entity<Lyrics>,
    /// Режим текста песни (Ctrl+T). Остаётся и после того, как окно спрятали:
    /// закреплённая карточка с текстом — маленькое караоке.
    lyrics_shown: bool,
    /// Текст на экране сейчас. В режиме текста у трека без слов на экране обычный
    /// плеер, а текст вернётся со следующей песней, где он есть.
    lyrics_view: bool,
    /// У какого трека уже сказали, что текста нет: говорим один раз.
    lyrics_told: Option<String>,
    viz: Entity<Viz>,
    toast: Entity<Toast>,
    line: Entity<Line>,
    list: Entity<List>,
    /// Экран входа: вместо шапки и визуализатора, пока человек не вошёл.
    login: Entity<Login>,
    input: Entity<InputState>,
    mode: Mode,
    /// Ключ `--liked`: включить «Мне нравится», когда придёт аккаунт.
    liked_on_account: bool,
    /// Идёт запись глобального сочетания в палитре.
    recording: Option<palette::Recording>,
    /// Сочетания команд карточки: по умолчанию и свои из настроек.
    bindings: Bindings,
    /// Что не так с каждым глобальным сочетанием (занято другой программой…).
    hotkey_errors: [Option<String>; HotkeyAction::COUNT],
    /// Последний поиск шёл (`searching`): чтобы заметить, когда он закончится.
    was_searching: bool,
    /// Запрос, поиск по которому закончился. Пока запрос не тот (его ещё печатают
    /// или ждут ответа), пустые результаты — не «ничего не нашлось».
    searched: Option<String>,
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

        // Без контекстного меню: в маленьком окне оно вылезает за край, а вставить
        // и так можно через Ctrl+V.
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(line::PLACEHOLDER)
                .context_menu(false)
        });
        let this = cx.weak_entity();
        let line = cx.new(|cx| Line::new(this, input.clone(), cx));
        let effect = start.effect.unwrap_or_else(|| settings.effect());
        let viz = cx.new(|cx| Viz::new(host.clone(), effect, start.fps, window, cx));
        let hero = cx.new(|cx| Hero::new(host.clone(), &viz, pinned, window, cx));
        let glow = cx.new(Glow::new);
        let title = cx.new(|cx| Title::new(host.clone(), &viz, title_room(), cx));
        let toast = cx.new(Toast::new);
        let list = cx.new(List::new);
        let login = cx.new(|cx| Login::new(host.clone(), cx));
        let lyrics = {
            let (host, hero) = (host.clone(), hero.clone());
            cx.new(|cx| Lyrics::new(host, hero, &viz, pinned, window, cx))
        };

        let subscriptions = vec![
            // Сочетания команд (свои у каждого): нажатие сверяется с таблицей раньше,
            // чем его получит строка ввода.
            {
                let this = cx.weak_entity();
                cx.intercept_keystrokes(move |event, window, cx| {
                    let handled = this
                        .update(cx, |card, cx| card.shortcut(&event.keystroke, window, cx))
                        .unwrap_or(false);
                    if handled {
                        cx.stop_propagation();
                    }
                })
            },
            cx.subscribe_in(
                &input,
                window,
                |card, input, event: &InputEvent, window, cx| match event {
                    // В палитре строка ищет по командам, а не по музыке.
                    InputEvent::Change if card.mode == Mode::Palette => {
                        card.refresh_list(cx);
                        card.list.update(cx, |list, cx| list.select(0, cx));
                    }
                    InputEvent::Change => {
                        let query = input.read(cx).text().to_string();
                        let empty = query.is_empty();
                        card.command(Command::SetQuery(query), cx);
                        card.query_changed(empty, cx);
                    }
                    InputEvent::PressEnter { .. } => card.enter(window, cx),
                    _ => {}
                },
            ),
            cx.subscribe_in(&list, window, |card, _, event: &Picked, window, cx| {
                card.activate(event.0, window, cx)
            }),
            cx.subscribe_in(&host, window, |card, _, event: &Changed, window, cx| {
                card.changed(event.0, window, cx)
            }),
            // Клик по визуализатору: следующий эффект.
            cx.subscribe(&viz, |card, _, _: &viz::NextEffect, cx| {
                card.next_effect(cx)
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
        let (hotkeys, hotkey_errors) = register_hotkeys(&settings);
        let problem = hotkey_errors[HotkeyAction::ToggleWindow.index()].clone();
        hero.update(cx, |hero, cx| hero.set_hotkey_problem(problem, cx));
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
            let activate = !start.inactive;
            cx.defer_in(window, move |card, window, cx| {
                card.reveal(activate, window, cx)
            });
        }
        if start.wave {
            host.update(cx, |host, cx| host.command(Command::StartWave, cx));
        }
        let mut card = Self {
            host,
            hero,
            glow,
            title,
            lyrics,
            lyrics_shown: false,
            lyrics_view: false,
            lyrics_told: None,
            viz,
            toast,
            line,
            list,
            login,
            input,
            mode: Mode::Player,
            liked_on_account: start.liked,
            recording: None,
            bindings: Bindings::load(&settings.keys),
            hotkey_errors,
            was_searching: false,
            searched: None,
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
        card.load_shelf(cx);
        if start.lyrics {
            card.toggle_lyrics(cx);
        }
        card
    }

    pub fn command(&mut self, command: Command, cx: &mut Context<Self>) {
        self.host.update(cx, |host, cx| host.command(command, cx));
    }

    fn changed(&mut self, changed: Changes, window: &mut Window, cx: &mut Context<Self>) {
        // `--liked`: «Мне нравится» играет, как только известен аккаунт (до него
        // контроллер не знает, чьи это лайки).
        if self.liked_on_account
            && changed.contains(Changes::ACCOUNT)
            && self.host.read(cx).ctl().account().is_some()
        {
            self.liked_on_account = false;
            self.command(Command::PlayLiked, cx);
        }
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
        if self.lyrics_shown && changed.intersects(Changes::LYRICS | Changes::QUEUE) {
            self.sync_lyrics_view(cx);
        }
        if changed.contains(Changes::SEARCH) {
            let search = self.host.read(cx).ctl().search();
            if self.was_searching && !search.searching {
                self.searched = Some(search.query.clone());
            }
            self.was_searching = search.searching;
        }
        if self.mode != Mode::Player && changed.intersects(list_changes()) {
            self.refresh_list(cx);
        }
        // Вошли или вышли: экран входа сменяется плеером и обратно.
        if changed.contains(Changes::AUTH) {
            if self.mode != Mode::Palette {
                self.set_mode(Mode::Player, cx);
            }
            self.load_shelf(cx);
            cx.notify();
        }
    }

    // ——— Список ———

    /// Сменить режим: что показано над строкой ввода.
    fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        let was = self.mode;
        self.mode = mode;
        if mode != Mode::Palette {
            self.recording = None;
        }
        let listed = mode != Mode::Player;
        self.viz.update(cx, |viz, cx| viz.set_dim(listed, cx));
        let palette = mode == Mode::Palette;
        self.line
            .update(cx, |line, cx| line.set_palette(palette, cx));
        // «Твоё» и поиск показывают плейлисты: запросить их, если ещё не пришли.
        if matches!(mode, Mode::Own | Mode::Search) {
            let own = self.host.read(cx).ctl().own();
            if own.playlists.is_empty() && !own.loading {
                self.command(Command::LoadOwn, cx);
            }
        }
        if listed {
            self.refresh_list(cx);
            // Список открылся заново или сменилось, что в нём: выбор — с начала.
            if was != mode {
                self.list.update(cx, |list, cx| list.select(0, cx));
            }
        } else {
            // Следующий поиск не покажет строки прошлого.
            self.list
                .update(cx, |list, cx| list.set_items(Vec::new(), cx));
        }
        cx.notify();
    }

    fn refresh_list(&mut self, cx: &mut Context<Self>) {
        let items = self.items(cx);
        self.list.update(cx, |list, cx| list.set_items(items, cx));
    }

    /// Строка ввода опустела или в ней появился текст.
    fn query_changed(&mut self, empty: bool, cx: &mut Context<Self>) {
        match self.mode {
            Mode::Search if empty => self.set_mode(Mode::Player, cx),
            Mode::Search => self.refresh_list(cx),
            _ if !empty && self.host.read(cx).ctl().signed_in() => self.set_mode(Mode::Search, cx),
            _ => {}
        }
    }

    /// Что показывать в списке в текущем режиме.
    fn items(&self, cx: &App) -> Vec<Item> {
        match self.mode {
            Mode::Player => Vec::new(),
            Mode::Palette => self.palette_items(cx),
            Mode::Own => own_items(self.own_rows(cx).into_iter().map(|(_, row)| row)),
            Mode::Search => {
                let ctl = self.host.read(cx).ctl();
                let search = ctl.search();
                let own = self.own_found(cx).into_iter().map(|(_, row)| row);
                let done = !search.searching && self.searched.as_ref() == Some(&search.query);
                let playing = ctl.current().map(|t| t.id.as_str());
                search_items(own, &search.results, done, playing).unwrap_or_else(|| {
                    // Ответа ещё нет: прежние строки, чтобы список не мигал.
                    let shown = self.list.read(cx).items();
                    if shown.is_empty() {
                        own_items(self.own_found(cx).into_iter().map(|(_, row)| row))
                    } else {
                        shown.to_vec()
                    }
                })
            }
        }
    }

    /// «Твоё»: что слушать, кроме поиска.
    fn own_rows(&self, cx: &App) -> Vec<(Own, Row)> {
        let ctl = self.host.read(cx).ctl();
        let source = ctl.queue().source();
        let playing = |on: bool| on.then(|| SharedString::from("играет"));
        let mut rows = vec![
            (
                Own::Wave,
                Row {
                    title: "Моя волна".into(),
                    sub: Some("Подбирается на ходу".into()),
                    icon: Some(icons::WAVE),
                    note: playing(ctl.in_wave()),
                    ..Row::default()
                },
            ),
            (
                Own::Liked,
                Row {
                    title: "Мне нравится".into(),
                    sub: Some(tracks(ctl.liked_count()).into()),
                    icon: Some(icons::HEART),
                    note: playing(source == Some(&Source::Liked)),
                    ..Row::default()
                },
            ),
        ];
        rows.extend(ctl.own().playlists.iter().enumerate().map(|(i, p)| {
            let on = matches!(source, Some(Source::Playlist { kind, .. }) if *kind == p.kind);
            (
                Own::Playlist(i),
                Row {
                    title: p.title.clone().into(),
                    sub: Some(tracks(p.track_count as usize).into()),
                    icon: Some(icons::PLAYLIST),
                    note: playing(on),
                    ..Row::default()
                },
            )
        }));
        rows
    }

    /// «Своё», подходящее под запрос в строке.
    fn own_found(&self, cx: &App) -> Vec<(Own, Row)> {
        let query = &self.host.read(cx).ctl().search().query;
        self.own_rows(cx)
            .into_iter()
            .filter(|(_, row)| matches(&row.title, query))
            .collect()
    }

    /// Enter или клик по строке `row`.
    fn activate(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        match self.mode {
            Mode::Player => {}
            Mode::Palette => self.palette_activate(row, window, cx),
            Mode::Own => {
                if let Some((own, _)) = self.own_rows(cx).into_iter().nth(row) {
                    self.run_own(own, window, cx);
                }
            }
            Mode::Search => {
                let own = self.own_found(cx);
                if let Some((own, _)) = own.get(row) {
                    self.run_own(*own, window, cx);
                    return;
                }
                let search = self.host.read(cx).ctl().search();
                let track = row - own.len();
                if search.searching || track >= search.results.len() {
                    self.command(Command::SearchNow, cx);
                } else {
                    self.command(Command::PlayResult(track), cx);
                    self.done(window, cx);
                }
            }
        }
    }

    fn run_own(&mut self, own: Own, window: &mut Window, cx: &mut Context<Self>) {
        match own {
            Own::Wave => self.command(Command::StartWave, cx),
            Own::Liked => self.command(Command::PlayLiked, cx),
            Own::Playlist(i) => self.command(Command::PlayPlaylist(i), cx),
        }
        self.done(window, cx);
    }

    /// Выбор сделан: строка снова пустая (пробел — снова пауза), на месте списка —
    /// плеер.
    fn done(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.clean(window, cx));
        self.placeholder(false, window, cx);
        self.set_mode(Mode::Player, cx);
    }

    /// Подсказка в пустой строке: в палитре строка ищет по командам.
    fn placeholder(&self, palette: bool, window: &mut Window, cx: &mut Context<Self>) {
        let text = if palette {
            line::PLACEHOLDER_PALETTE
        } else {
            line::PLACEHOLDER
        };
        self.input
            .update(cx, |input, cx| input.set_placeholder(text, window, cx));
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

    /// Enter: на экране входа — открыть сайт; в списке — выбранная строка.
    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ctl = self.host.read(cx).ctl();
        if !ctl.signed_in() && self.mode != Mode::Palette {
            match &ctl.login().code {
                Some(code) => cx.open_url(&code.verification_url),
                None => self.command(Command::RequestCode, cx),
            }
            return;
        }
        if self.mode == Mode::Player {
            return;
        }
        match self.list.read(cx).selected() {
            Some(row) => self.activate(row, window, cx),
            // Выбрать нечего — «Ничего не нашлось»: поискать ещё раз.
            None if self.mode == Mode::Search => self.command(Command::SearchNow, cx),
            None => {}
        }
    }

    /// Esc: сначала очистить строку, потом закрыть список, потом спрятать окно.
    pub fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let empty = self.input.read(cx).text().len() == 0;
        if self.mode == Mode::Palette {
            // В палитре Esc сначала стирает запрос, потом закрывает её.
            if empty {
                self.done(window, cx);
            } else {
                self.input.update(cx, |input, cx| input.clean(window, cx));
            }
        } else if !empty {
            self.input.update(cx, |input, cx| input.clean(window, cx));
            self.set_mode(Mode::Player, cx);
        } else if self.mode == Mode::Own {
            self.set_mode(Mode::Player, cx);
        } else if self.lyrics_view {
            self.toggle_lyrics(cx);
        } else {
            self.hide(window, cx);
        }
    }

    /// Список своих плейлистов для полки на старте: после входа он нужен сразу.
    /// Спрятанному окну полка не нужна: грузим, когда его покажут.
    fn load_shelf(&mut self, cx: &mut Context<Self>) {
        let ctl = self.host.read(cx).ctl();
        let have = !ctl.own().playlists.is_empty() || ctl.own().loading;
        if self.visible && ctl.signed_in() && !have {
            self.command(Command::LoadOwn, cx);
        }
    }

    /// Ctrl+T: текст песни на месте шапки, от визуализатора остаётся шкала трека.
    pub fn toggle_lyrics(&mut self, cx: &mut Context<Self>) {
        self.lyrics_shown = !self.lyrics_shown;
        let shown = self.lyrics_shown;
        // Спрятанному окну текст не нужен: грузить начнём, когда его покажут.
        self.command(Command::ShowLyrics(shown && self.visible), cx);
        // Попросили сами — сказать, что текста нет, даже если уже говорили.
        self.lyrics_told = None;
        self.set_lyrics_view(shown, cx);
        if shown {
            self.sync_lyrics_view(cx);
        }
    }

    /// Текст пришёл, его нет или сменился трек: показать текст или плеер.
    fn sync_lyrics_view(&mut self, cx: &mut Context<Self>) {
        let ctl = self.host.read(cx).ctl();
        let track = ctl.current().map(|t| t.id.clone());
        let (view, say) = match ctl.lyrics() {
            // Ничего не играет: на экране волна наготове, текст — с первой песней.
            _ if track.is_none() => (false, None),
            Some(LyricsState::Ready(_)) => (true, None),
            Some(LyricsState::Missing) => (false, Some("У этого трека нет текста")),
            Some(LyricsState::Failed) => (false, Some("Текст песни не загрузился")),
            // Грузится: пока на экране то же, что было.
            Some(LyricsState::Loading) | None => (self.lyrics_view, None),
        };
        if let Some(text) = say
            && self.lyrics_told != track
        {
            self.lyrics_told = track;
            self.toast.update(cx, |toast, cx| toast.say(text, cx));
        }
        self.set_lyrics_view(view, cx);
    }

    fn set_lyrics_view(&mut self, view: bool, cx: &mut Context<Self>) {
        if self.lyrics_view != view {
            self.lyrics_view = view;
            self.viz.update(cx, |viz, cx| viz.set_bare(view, cx));
            cx.notify();
        }
    }

    /// ↓: по списку вниз; в пустой строке под плеером — открыть «Твоё».
    pub fn select_next(&mut self, cx: &mut Context<Self>) {
        match self.mode {
            Mode::Player => {
                if self.input.read(cx).text().len() == 0 && self.host.read(cx).ctl().signed_in() {
                    self.set_mode(Mode::Own, cx);
                }
            }
            _ => self.list.update(cx, |list, cx| list.select_next(cx)),
        }
    }

    /// Открыть «Твоё».
    fn open_own(&mut self, cx: &mut Context<Self>) {
        if self.host.read(cx).ctl().signed_in() {
            self.set_mode(Mode::Own, cx);
        }
    }

    /// ↑: по списку вверх.
    pub fn select_prev(&mut self, cx: &mut Context<Self>) {
        if self.mode != Mode::Player {
            self.list.update(cx, |list, cx| list.select_prev(cx));
        }
    }

    /// Лайк текущему треку (или снять) — с подсказкой, что вышло.
    pub(super) fn like(&mut self, cx: &mut Context<Self>) {
        self.command(Command::ToggleLike, cx);
        let ctl = self.host.read(cx).ctl();
        let Some(track) = ctl.current() else { return };
        let text = if ctl.is_liked(track) {
            "Добавлено в «Мне нравится»"
        } else {
            "Убрано из «Мне нравится»"
        };
        self.toast.update(cx, |toast, cx| toast.say(text, cx));
    }

    /// Дизлайк: трек пропускается, волна запоминает.
    pub(super) fn dislike(&mut self, cx: &mut Context<Self>) {
        let ctl = self.host.read(cx).ctl();
        if ctl.current().is_none() {
            return;
        }
        let text = if ctl.in_wave() {
            "Дизлайк: волна больше его не поставит"
        } else {
            "Дизлайк: трек пропущен"
        };
        self.command(Command::Dislike, cx);
        self.toast.update(cx, |toast, cx| toast.say(text, cx));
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
        self.lyrics
            .update(cx, |lyrics, cx| lyrics.set_pinned(pinned, cx));
        let text = if pinned {
            "Закреплено поверх окон"
        } else {
            "Откреплено"
        };
        self.toast.update(cx, |toast, cx| toast.say(text, cx));
    }

    // ——— Визуализатор ———

    /// Tab и клик по визуализатору: следующий эффект.
    pub fn next_effect(&mut self, cx: &mut Context<Self>) {
        let kind = self.viz.read(cx).effect().next();
        self.set_effect(kind, cx);
    }

    /// Shift+Tab: предыдущий эффект.
    pub fn prev_effect(&mut self, cx: &mut Context<Self>) {
        let kind = self.viz.read(cx).effect().previous();
        self.set_effect(kind, cx);
    }

    /// Показать эффект и запомнить его до следующего запуска.
    fn set_effect(&mut self, kind: EffectKind, cx: &mut Context<Self>) {
        self.viz.update(cx, |viz, cx| viz.set_effect(kind, cx));
        self.settings.effect = Some(kind.id().into());
        self.save(|s| s.effect = Some(kind.id().into()));
        self.toast
            .update(cx, |toast, cx| toast.say(viz::announce(kind), cx));
    }

    // ——— Окно ———

    /// Показать окно, созданное невидимым, или спрятанное.
    /// Показ — из отдельной задачи, когда текущий обработчик gpui уже вернулся
    /// (почему — в `platform::Raw`).
    fn reveal(&mut self, activate: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(raw) = platform::raw(window) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            raw.show(activate);
            let _ = this.update_in(cx, |card, window, cx| {
                if activate {
                    window.activate_window();
                    card.input.update(cx, |input, cx| input.focus(window, cx));
                }
                // Кадры могли потеряться, пока окно было спрятано: начать заново.
                card.viz.update(cx, |viz, cx| viz.wake(window, cx));
            });
        })
        .detach();
    }

    fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reveal(true, window, cx);
        if !self.visible {
            self.visible = true;
            self.command(Command::SetVisible(true), cx);
            self.load_shelf(cx);
            if self.lyrics_shown {
                self.command(Command::ShowLyrics(true), cx);
            }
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
        if self.lyrics_shown {
            self.command(Command::ShowLyrics(false), cx);
        }
        // В следующий раз карточка откроется плеером, с пустой строкой.
        self.input.update(cx, |input, cx| input.clean(window, cx));
        self.placeholder(false, window, cx);
        self.set_mode(Mode::Player, cx);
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
        // Во время записи сочетания нажали уже назначенное: система отдала его как
        // сочетание, а не как клавиши. Действие не выполняем, говорим, что занято.
        if let (Outside::Hotkey(action), true) = (&event, self.recording.is_some()) {
            self.record_problem(Some(format!("Уже назначено: {}", action.label())));
            self.refresh_list(cx);
            return;
        }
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
            Outside::Hotkey(HotkeyAction::Like) => self.like(cx),
            Outside::Hotkey(HotkeyAction::Dislike) => self.dislike(cx),
            Outside::Hotkey(HotkeyAction::VolumeUp) => self.command(Command::VolumeBy(0.05), cx),
            Outside::Hotkey(HotkeyAction::VolumeDown) => self.command(Command::VolumeBy(-0.05), cx),
            Outside::Tray(TrayAction::Toggle)
                if !self.visible
                    && self
                        .blur_hidden_at
                        .is_some_and(|t| t.elapsed() < BLUR_CLICK) => {}
            Outside::Tray(TrayAction::Toggle) if self.visible => self.hide(window, cx),
            // «Настройки» в трее — палитра сразу на сочетаниях.
            Outside::Tray(TrayAction::Settings) => {
                self.show(window, cx);
                if self.host.read(cx).ctl().signed_in() {
                    self.open_hotkeys(window, cx);
                }
            }
            Outside::Tray(TrayAction::Toggle | TrayAction::Show) | Outside::AnotherLaunch => {
                self.show(window, cx)
            }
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

/// Сколько места в строке шапки достаётся названию: от обложки до сердца.
fn title_room() -> f32 {
    look::WIDTH - 2.0 * hero::PAD - hero::COVER - hero::GAP - hero::HEART_ROOM
}

/// Подходит ли название под запрос: без учёта регистра и пробелов по краям.
fn matches(title: &str, query: &str) -> bool {
    let query = query.trim();
    !query.is_empty() && title.to_lowercase().contains(&query.to_lowercase())
}

/// Группа «Твоё»; если в ней ничего нет — и заголовка нет.
fn own_items(rows: impl IntoIterator<Item = Row>) -> Vec<Item> {
    let rows: Vec<Item> = rows.into_iter().map(Item::Row).collect();
    if rows.is_empty() {
        return rows;
    }
    let mut items = Vec::with_capacity(rows.len() + 1);
    items.push(Item::Header("Твоё".into()));
    items.extend(rows);
    items
}

/// Список поиска: подходящее «своё», потом треки. `done` — поиск по этому запросу
/// закончился; `playing` — id трека, что играет сейчас. `None` — ответа ещё нет,
/// показывать нечего нового.
fn search_items(
    own: impl IntoIterator<Item = Row>,
    results: &[Track],
    done: bool,
    playing: Option<&str>,
) -> Option<Vec<Item>> {
    if results.is_empty() && !done {
        return None;
    }
    let mut items = own_items(own);
    if results.is_empty() {
        items.push(Item::Note("Ничего не нашлось".into()));
        return Some(items);
    }
    items.reserve(results.len() + 1);
    items.push(Item::Header("Треки".into()));
    items.extend(results.iter().map(|t| {
        Item::Row(Row {
            title: track_title(t).into(),
            sub: Some(t.artists_line().into()),
            tail: Some(clock(t.duration_ms).into()),
            accent: playing == Some(t.id.as_str()),
            ..Row::default()
        })
    }));
    Some(items)
}

/// Название с версией в скобках, как в шапке.
fn track_title(t: &Track) -> String {
    match &t.version {
        Some(v) => format!("{} ({v})", t.title),
        None => t.title.clone(),
    }
}

/// «1 трек», «3 трека», «25 треков».
fn tracks(n: usize) -> String {
    let word = match (n % 10, n % 100) {
        (_, 11..=14) => "треков",
        (1, _) => "трек",
        (2..=4, _) => "трека",
        _ => "треков",
    };
    format!("{n} {word}")
}

/// Длительность «м:сс».
fn clock(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}", s / 60, s % 60)
}

/// Зарегистрировать глобальные сочетания из настроек. Занятое другой программой
/// сочетание — не повод не запускаться: оно просто не сработает.
fn register_hotkeys(
    settings: &Settings,
) -> (Option<Hotkeys>, [Option<String>; HotkeyAction::COUNT]) {
    let mut errors: [Option<String>; HotkeyAction::COUNT] = Default::default();
    let mut hotkeys = match Hotkeys::new() {
        Ok(h) => h,
        Err(e) => {
            eprintln!("minip: {e}");
            errors[HotkeyAction::ToggleWindow.index()] = Some(e.to_string());
            return (None, errors);
        }
    };
    for action in HotkeyAction::ALL {
        if let Err(e) = hotkeys.set(action, settings.hotkey(action)) {
            eprintln!("minip: {e}");
            errors[action.index()] = Some(e.to_string());
        }
    }
    (Some(hotkeys), errors)
}

impl Render for Card {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // У каждой части — точный размер: без него gpui не может её кэшировать.
        let viz_bottom = LINE + VIZ_GAP;
        // С текстом песни визуализатор сжат в полосу.
        let viz_height = if self.lyrics_view {
            viz::BARE
        } else {
            VIZ_HEIGHT
        };
        // Название — в строке шапки справа от обложки, отдельной частью: оно движется.
        // Ничего не играет: на месте визуализатора полка своего, его самого нет.
        let ctl = self.host.read(cx).ctl();
        let idle = ctl.current().is_none() && !ctl.wave_starting();
        // На старте плитка волны меньше обложки и ниже: название ближе к краю и ниже.
        let (tile, top) = if idle {
            (hero::IDLE_TILE, hero::IDLE_TOP + hero::IDLE_TITLE_DROP)
        } else {
            (hero::COVER, hero::PAD)
        };
        let title = StyleRefinement::default()
            .absolute()
            .left(px(hero::PAD + tile + hero::GAP))
            .top(px(top))
            .w(px(title_room()))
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
            .bottom(px(viz_bottom + viz_height));
        let viz = StyleRefinement::default()
            .absolute()
            .left(px(VIZ_INSET))
            .right(px(VIZ_INSET))
            .bottom(px(viz_bottom))
            .h(px(viz_height));
        let bottom = StyleRefinement::default()
            .absolute()
            .left_0()
            .right_0()
            .bottom_0()
            .h(px(LINE));
        let card = div()
            .size_full()
            .relative()
            .bg(cx.global::<Look>().bg)
            .text_color(TEXT)
            .font_family(FONT)
            // Свечение — самый нижний слой, под всем остальным.
            .child(
                self.glow
                    .clone()
                    .cached(StyleRefinement::default().absolute().inset_0()),
            );
        // Над строкой ввода — вся карточка.
        let above = || {
            StyleRefinement::default()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom(px(LINE))
        };
        // Пока человек не вошёл, вместо плеера — экран входа.
        if self.mode == Mode::Player && !self.host.read(cx).ctl().signed_in() {
            return card
                .child(drag_zone(LINE))
                .child(self.login.clone().cached(above()))
                .child(self.line.clone().cached(bottom));
        }
        if self.mode == Mode::Player && idle {
            return card
                .child(drag_zone(LINE))
                .child(self.hero.clone().cached(above()))
                .child(self.title.clone().cached(title))
                .child(self.toast.clone().cached(toast))
                .child(self.line.clone().cached(bottom));
        }
        let mut card = card.child(self.viz.clone().cached(viz));
        card = if self.mode == Mode::Player && self.lyrics_view {
            card.child(drag_zone(viz_bottom + viz_height))
                .child(self.lyrics.clone().cached(top))
        } else if self.mode == Mode::Player {
            card.child(drag_zone(viz_bottom + viz_height))
                .child(self.hero.clone().cached(top))
                .child(self.title.clone().cached(title))
        } else {
            // Список — на месте шапки, поверх приглушённого визуализатора.
            card.child(self.list.clone().cached(above()))
        };
        card.child(self.toast.clone().cached(toast))
            .child(self.line.clone().cached(bottom))
    }
}

/// Пустое место над всем, что ниже `bottom` пикселей от низа: за него карточку
/// можно перетащить. Зона лежит под шапкой (или экраном входа), поэтому сердце
/// и булавка ловят клик сами.
///
/// Зона — здесь, а не в кэшированной части: часть, взятую из кэша, gpui переносит
/// в кадр без её зон окна (`reuse_paint` не копирует `window_control_hitboxes`).
/// Тогда карточка перетаскивалась бы, только если последний кадр перерисовал
/// шапку, а на кадрах визуализатора это почти никогда. Корень рисуется на каждом
/// кадре.
fn drag_zone(bottom: f32) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom(px(bottom))
        .window_control_area(WindowControlArea::Drag)
}

#[cfg(test)]
mod tests {
    // Не `use super::*`: вместе с gpui оттуда пришёл бы его макрос `test`.
    use minip_core::model::Track;

    use super::{clock, matches, own_items, search_items, track_title};
    use crate::views::list::{Item, Row};

    fn track(id: &str, title: &str, version: Option<&str>, ms: u64) -> Track {
        Track {
            id: id.into(),
            album_id: None,
            title: title.into(),
            version: version.map(String::from),
            artists: vec!["Кино".into(), "Цой".into()],
            cover_uri: None,
            duration_ms: ms,
            available: true,
        }
    }

    fn wave() -> Row {
        Row {
            title: "Моя волна".into(),
            ..Row::default()
        }
    }

    fn titles(items: &[Item]) -> Vec<String> {
        items
            .iter()
            .map(|i| match i {
                Item::Header(t) => format!("# {t}"),
                Item::Row(r) => r.title.to_string(),
                Item::Note(t) => format!("~ {t}"),
            })
            .collect()
    }

    #[test]
    fn durations_are_minutes_and_seconds() {
        assert_eq!(clock(209_000), "3:29");
        assert_eq!(clock(5_400), "0:05");
        assert_eq!(clock(725_999), "12:05");
    }

    #[test]
    fn a_version_goes_in_brackets() {
        assert_eq!(track_title(&track("1", "Песня", None, 0)), "Песня");
        assert_eq!(
            track_title(&track("1", "Песня", Some("Live"), 0)),
            "Песня (Live)"
        );
    }

    #[test]
    fn own_rows_match_the_query_ignoring_case() {
        assert!(matches("Моя волна", "ВОЛ"));
        assert!(matches("Моя волна", "  моя "));
        assert!(!matches("Моя волна", "кино"));
        assert!(!matches("Моя волна", "   "));
    }

    #[test]
    fn an_empty_own_group_has_no_header() {
        assert!(own_items(Vec::new()).is_empty());
        assert_eq!(titles(&own_items([wave()])), ["# Твоё", "Моя волна"]);
    }

    #[test]
    fn results_follow_own_rows_and_mark_the_playing_track() {
        let results = [
            track("1", "Группа крови", None, 286_000),
            track("2", "Кукушка", Some("Remastered"), 400_000),
        ];
        let items = search_items([wave()], &results, true, Some("2")).unwrap();
        assert_eq!(
            titles(&items),
            [
                "# Твоё",
                "Моя волна",
                "# Треки",
                "Группа крови",
                "Кукушка (Remastered)"
            ]
        );
        let Item::Row(first) = &items[3] else {
            panic!("строка трека")
        };
        assert_eq!(first.sub.as_deref(), Some("Кино, Цой"));
        assert_eq!(first.tail.as_deref(), Some("4:46"));
        assert!(!first.accent);
        let Item::Row(second) = &items[4] else {
            panic!("строка трека")
        };
        assert!(second.accent, "играет — цветом акцента");
    }

    #[test]
    fn nothing_new_is_shown_until_the_search_answers() {
        assert!(search_items([wave()], &[], false, None).is_none());
        let found = [track("1", "a", None, 0)];
        assert!(
            search_items(Vec::new(), &found, false, None).is_some(),
            "прежние результаты ещё показаны"
        );
    }

    #[test]
    fn an_empty_answer_says_so() {
        let items = search_items(Vec::new(), &[], true, None).unwrap();
        assert_eq!(titles(&items), ["~ Ничего не нашлось"]);
        let items = search_items([wave()], &[], true, None).unwrap();
        assert_eq!(
            titles(&items),
            ["# Твоё", "Моя волна", "~ Ничего не нашлось"]
        );
    }
}
