//! Список над строкой ввода: «Твоё» (↓ в пустой строке) и поиск. Палитра показывает
//! свои строки в том же списке (`palette.rs`).

use gpui_kit::*;
use minip_core::controller::{Changes, Command, Source};
use minip_core::model::Track;

use super::{Card, Mode};
use crate::icons;
use crate::views::line;
use crate::views::list::{Item, Row};

/// Что из «своего» стоит за строкой списка: что делать, когда её выбрали.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Own {
    Wave,
    Liked,
    /// Плейлист с этим номером в `ctl.own().playlists`.
    Playlist(usize),
}

/// Изменения плеера, от которых меняется список.
pub(super) fn changes() -> Changes {
    Changes::SEARCH
        | Changes::QUEUE
        | Changes::PLAYBACK
        | Changes::WAVE
        | Changes::SHUFFLE
        | Changes::ACCOUNT
        | Changes::LIKES
        | Changes::OWN
}

impl Card {
    /// Сменить режим: что показано над строкой ввода.
    pub(super) fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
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
        // «Твоё» и поиск показывают плейлисты.
        if matches!(mode, Mode::Own | Mode::Search) {
            self.load_own(cx);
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

    pub(super) fn refresh_list(&mut self, cx: &mut Context<Self>) {
        let items = self.items(cx);
        self.list.update(cx, |list, cx| list.set_items(items, cx));
    }

    /// Строка ввода опустела или в ней появился текст.
    pub(super) fn query_changed(&mut self, empty: bool, cx: &mut Context<Self>) {
        match self.mode {
            Mode::Search if empty => self.set_mode(Mode::Player, cx),
            Mode::Search => self.refresh_list(cx),
            _ if !empty && self.host.read(cx).ctl().signed_in() => self.set_mode(Mode::Search, cx),
            _ => {}
        }
    }

    /// Поиск сменился: запомнить запрос, по которому он закончился.
    pub(super) fn note_search_done(&mut self, cx: &mut Context<Self>) {
        let search = self.host.read(cx).ctl().search();
        if self.was_searching && !search.searching {
            self.searched = Some(search.query.clone());
        }
        self.was_searching = search.searching;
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
            .filter(|(_, row)| fits_query(&row.title, query))
            .collect()
    }

    /// Enter или клик по строке `row`.
    pub(super) fn activate(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        match self.mode {
            Mode::Player => {}
            Mode::Palette => self.palette_activate(row, cx),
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
    pub(super) fn done(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_line(window, cx);
        self.placeholder(false, window, cx);
        self.set_mode(Mode::Player, cx);
    }

    /// Подсказка в пустой строке: в палитре строка ищет по командам.
    pub(super) fn placeholder(&self, palette: bool, window: &mut Window, cx: &mut Context<Self>) {
        let text = if palette {
            line::PLACEHOLDER_PALETTE
        } else {
            line::PLACEHOLDER
        };
        self.input
            .update(cx, |input, cx| input.set_placeholder(text, window, cx));
    }

    /// Enter: на экране входа — открыть сайт с кодом (кода нет — попросить новый);
    /// в списке — выбранная строка.
    pub(super) fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    /// ↓: по списку вниз; в пустой строке под плеером — открыть «Твоё».
    pub fn select_next(&mut self, cx: &mut Context<Self>) {
        match self.mode {
            Mode::Player => {
                if self.line_is_empty(cx) {
                    self.open_own(cx);
                }
            }
            _ => self.list.update(cx, |list, cx| list.select_next(cx)),
        }
    }

    /// ↑: по списку вверх.
    pub fn select_prev(&mut self, cx: &mut Context<Self>) {
        if self.mode != Mode::Player {
            self.list.update(cx, |list, cx| list.select_prev(cx));
        }
    }

    pub(super) fn open_own(&mut self, cx: &mut Context<Self>) {
        if self.host.read(cx).ctl().signed_in() {
            self.set_mode(Mode::Own, cx);
        }
    }

    /// Свои плейлисты для полки на старте: после входа они нужны сразу.
    /// Спрятанному окну полка не нужна: грузим, когда его покажут.
    pub(super) fn load_shelf(&mut self, cx: &mut Context<Self>) {
        if self.visible && self.host.read(cx).ctl().signed_in() {
            self.load_own(cx);
        }
    }

    /// Запросить свои плейлисты, если их ещё нет и они не грузятся.
    fn load_own(&mut self, cx: &mut Context<Self>) {
        let own = self.host.read(cx).ctl().own();
        if own.playlists.is_empty() && !own.loading {
            self.command(Command::LoadOwn, cx);
        }
    }
}

/// Подходит ли название под запрос: без учёта регистра и пробелов по краям.
fn fits_query(title: &str, query: &str) -> bool {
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

#[cfg(test)]
mod tests {
    // Не `use super::*`: вместе с gpui оттуда пришёл бы его макрос `test`.
    use minip_core::model::Track;

    use super::{clock, fits_query, own_items, search_items, track_title, tracks};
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
    fn track_counts_agree_with_the_number() {
        assert_eq!(tracks(1), "1 трек");
        assert_eq!(tracks(3), "3 трека");
        assert_eq!(tracks(25), "25 треков");
        assert_eq!(tracks(11), "11 треков");
        assert_eq!(tracks(21), "21 трек");
        assert_eq!(tracks(112), "112 треков");
        assert_eq!(tracks(0), "0 треков");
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
        assert!(fits_query("Моя волна", "ВОЛ"));
        assert!(fits_query("Моя волна", "  моя "));
        assert!(!fits_query("Моя волна", "кино"));
        assert!(!fits_query("Моя волна", "   "));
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
