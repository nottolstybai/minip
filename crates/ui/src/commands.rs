//! Палитра команд (Ctrl+K): что в ней есть и что показать по запросу.
//!
//! Без gpui: список и поиск — чистые функции, экран только рисует их результат.

use minip_core::hotkey::Action;
use minip_core::visual::EffectKind;

/// Группа палитры. Порядок вариантов — порядок групп на экране.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Playback,
    Music,
    Window,
    Visualizer,
    Hotkeys,
    Account,
}

impl Group {
    pub const ALL: [Group; 6] = [
        Group::Playback,
        Group::Music,
        Group::Window,
        Group::Visualizer,
        Group::Hotkeys,
        Group::Account,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Group::Playback => "Воспроизведение",
            Group::Music => "Музыка",
            Group::Window => "Окно",
            Group::Visualizer => "Визуализатор",
            Group::Hotkeys => "Глобальные сочетания",
            Group::Account => "Аккаунт",
        }
    }
}

/// Команда палитры: что сделать. Исполняет её карточка.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    Toggle,
    Next,
    Prev,
    SeekForward,
    SeekBack,
    Shuffle,
    VolumeUp,
    VolumeDown,
    Like,
    Dislike,
    Own,
    Wave,
    Liked,
    /// Показать или спрятать текст песни.
    Lyrics,
    Pin,
    Hide,
    Quit,
    NextEffect,
    PrevEffect,
    /// Показать этот эффект визуализатора.
    Effect(EffectKind),
    Logout,
}

/// От чего зависят названия команд.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    pub shuffle: bool,
    pub pinned: bool,
    /// Текущий трек в «Мне нравится»: команда лайка его снимет.
    pub liked: bool,
    /// Подпись под «Выйти из аккаунта»: «Имя · Плюс» или «Имя · без Плюса». None — аккаунт ещё не загружен.
    pub account: Option<String>,
    /// Эффект визуализатора сейчас: его строка помечена.
    pub effect: EffectKind,
    /// Текст песни показан: команда его спрячет.
    pub lyrics: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub cmd: Cmd,
    pub group: Group,
    pub name: &'static str,
    /// Клавиши справа, по одной на чип: ["Alt", "→"]. Пусто — сочетания нет.
    pub keys: &'static [&'static str],
    /// Слова, по которым команду тоже можно найти, кроме названия.
    pub words: &'static str,
    /// Вторая строка под названием.
    pub sub: Option<String>,
    /// Выбрано сейчас: справа пометка «сейчас».
    pub now: bool,
}

/// Строка палитры.
#[derive(Debug, Clone, PartialEq)]
pub enum Found {
    Header(Group),
    Command(Entry),
    /// Глобальное сочетание: его можно записать прямо в палитре.
    Hotkey(Action),
}

/// Все команды по порядку групп.
pub fn entries(state: &State) -> Vec<Entry> {
    let cmd = |cmd, group, name, keys, words| Entry {
        cmd,
        group,
        name,
        keys,
        words,
        sub: None,
        now: false,
    };
    use Cmd::*;
    use Group::*;
    let mut out = vec![
        cmd(Toggle, Playback, "Играть / пауза", &["Space"], "плей стоп"),
        cmd(
            Next,
            Playback,
            "Следующий трек",
            &["Alt", "→"],
            "вперёд дальше",
        ),
        cmd(Prev, Playback, "Предыдущий трек", &["Alt", "←"], "назад"),
        cmd(
            SeekForward,
            Playback,
            "Вперёд на 10 секунд",
            &["Alt", "Shift", "→"],
            "перемотка",
        ),
        cmd(
            SeekBack,
            Playback,
            "Назад на 10 секунд",
            &["Alt", "Shift", "←"],
            "перемотка",
        ),
        cmd(
            Shuffle,
            Playback,
            if state.shuffle {
                "Играть по порядку"
            } else {
                "Перемешать"
            },
            &["Ctrl", "S"],
            "вперемешку случайно перемешивание порядок",
        ),
        cmd(
            VolumeUp,
            Playback,
            "Громче",
            &["Alt", "↑"],
            "громкость звук",
        ),
        cmd(
            VolumeDown,
            Playback,
            "Тише",
            &["Alt", "↓"],
            "громкость звук",
        ),
        cmd(
            Like,
            Music,
            if state.liked {
                "Убрать лайк"
            } else {
                "Лайк"
            },
            &["Ctrl", "L"],
            "нравится сердце",
        ),
        cmd(
            Dislike,
            Music,
            "Дизлайк",
            &["Ctrl", "D"],
            "не нравится пропустить",
        ),
        cmd(
            Own,
            Music,
            "Показать твоё",
            &["↓"],
            "мои коллекция список волна",
        ),
        cmd(Wave, Music, "Включить «Мою волну»", &[], "волна"),
        cmd(
            Liked,
            Music,
            "Включить «Мне нравится»",
            &[],
            "лайки коллекция",
        ),
        cmd(
            Lyrics,
            Music,
            if state.lyrics {
                "Скрыть текст песни"
            } else {
                "Текст песни"
            },
            &["Ctrl", "T"],
            "слова лирика караоке",
        ),
        cmd(
            Pin,
            Window,
            if state.pinned {
                "Открепить окно"
            } else {
                "Закрепить окно"
            },
            &["Ctrl", "P"],
            "поверх всех булавка",
        ),
        cmd(Hide, Window, "Спрятать окно", &["Esc"], "закрыть"),
        cmd(
            Quit,
            Window,
            "Выйти из minip",
            &[],
            "закрыть выход завершить",
        ),
        cmd(
            NextEffect,
            Visualizer,
            "Следующий эффект",
            &["Tab"],
            "эффект визуализатор",
        ),
        cmd(
            PrevEffect,
            Visualizer,
            "Предыдущий эффект",
            &["Shift", "Tab"],
            "эффект визуализатор",
        ),
    ];
    // По строке на каждый эффект: сочетания у них нет, его можно назначить.
    out.extend(EffectKind::ALL.map(|kind| Entry {
        now: kind == state.effect,
        ..cmd(
            Effect(kind),
            Visualizer,
            kind.label(),
            &[],
            "эффект визуализатор",
        )
    }));
    out.push(Entry {
        sub: state.account.clone(),
        ..cmd(Logout, Account, "Выйти из аккаунта", &[], "")
    });
    out
}

/// Что показать в палитре по запросу. Пустой запрос — всё. Заголовок ставится
/// только перед группой, в которой что-то нашлось. Сочетания (`Found::Hotkey`,
/// по одному на каждое `Action::ALL`) идут в группе `Hotkeys`.
pub fn find(query: &str, state: &State) -> Vec<Found> {
    let query = query.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    // Название группы входит в строку поиска: «сочет» покажет все сочетания.
    let fits = |hay: String| {
        let hay = hay.to_lowercase();
        words.iter().all(|w| hay.contains(w))
    };
    let commands = entries(state);
    let mut out = Vec::new();
    for group in Group::ALL {
        let start = out.len();
        out.push(Found::Header(group));
        if group == Group::Hotkeys {
            for action in Action::ALL {
                if fits(format!(
                    "{} сочетание горячая клавиша {}",
                    action.label(),
                    group.name()
                )) {
                    out.push(Found::Hotkey(action));
                }
            }
        }
        for e in commands.iter().filter(|e| e.group == group) {
            let sub = e.sub.as_deref().unwrap_or_default();
            if fits(format!("{} {} {} {}", e.name, e.words, sub, group.name())) {
                out.push(Found::Command(e.clone()));
            }
        }
        if out.len() == start + 1 {
            out.pop();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Cmd, Found, Group, State, entries, find};
    use minip_core::hotkey::Action;
    use minip_core::visual::EffectKind;

    fn names(found: &[Found]) -> Vec<String> {
        found
            .iter()
            .map(|f| match f {
                Found::Header(g) => format!("# {}", g.name()),
                Found::Command(e) => e.name.to_string(),
                Found::Hotkey(a) => format!("* {}", a.label()),
            })
            .collect()
    }

    fn headers(found: &[Found]) -> Vec<Group> {
        found
            .iter()
            .filter_map(|f| match f {
                Found::Header(g) => Some(*g),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn empty_query_shows_everything_by_group() {
        let state = State::default();
        let found = find("  ", &state);
        assert_eq!(headers(&found), Group::ALL);
        assert_eq!(
            found.len(),
            Group::ALL.len() + entries(&state).len() + Action::COUNT
        );
        assert_eq!(found[0], Found::Header(Group::Playback));
        // Под каждым заголовком — только своя группа.
        let mut current = None;
        for f in &found {
            match f {
                Found::Header(g) => current = Some(*g),
                Found::Command(e) => assert_eq!(Some(e.group), current),
                Found::Hotkey(_) => assert_eq!(current, Some(Group::Hotkeys)),
            }
        }
    }

    #[test]
    fn group_name_finds_all_hotkeys() {
        let found = find("сочет", &State::default());
        let mut expected = vec![Found::Header(Group::Hotkeys)];
        expected.extend(Action::ALL.map(Found::Hotkey));
        assert_eq!(found, expected);
    }

    #[test]
    fn words_find_commands() {
        let found = find("гром", &State::default());
        assert_eq!(
            names(&found),
            [
                "# Воспроизведение",
                "Громче",
                "Тише",
                "# Глобальные сочетания",
                "* Громче"
            ]
        );
    }

    #[test]
    fn group_name_finds_its_commands() {
        let found = find("окно", &State::default());
        assert_eq!(
            names(&found),
            [
                "# Окно",
                "Закрепить окно",
                "Спрятать окно",
                "Выйти из minip"
            ]
        );
    }

    #[test]
    fn case_does_not_matter() {
        assert_eq!(
            find("ГРОМЧЕ", &State::default()),
            find("громче", &State::default())
        );
        assert_eq!(names(&find("ГРОМЧЕ", &State::default()))[1], "Громче");
    }

    #[test]
    fn every_word_must_match() {
        let found = find("трек след", &State::default());
        // И команда, и одноимённое глобальное сочетание.
        assert_eq!(
            names(&found),
            [
                "# Воспроизведение",
                "Следующий трек",
                "# Глобальные сочетания",
                "* Следующий трек"
            ]
        );
        assert!(find("трек громче", &State::default()).is_empty());
    }

    #[test]
    fn names_follow_state() {
        let name = |state: &State, cmd: Cmd| {
            entries(state)
                .into_iter()
                .find(|e| e.cmd == cmd)
                .map(|e| e.name)
        };
        let off = State::default();
        let on = State {
            shuffle: true,
            pinned: true,
            account: Some("Имя · Плюс".into()),
            liked: true,
            effect: EffectKind::Scope,
            lyrics: true,
        };
        assert_eq!(name(&off, Cmd::Shuffle), Some("Перемешать"));
        assert_eq!(name(&off, Cmd::Lyrics), Some("Текст песни"));
        assert_eq!(name(&on, Cmd::Lyrics), Some("Скрыть текст песни"));
        assert_eq!(name(&on, Cmd::Shuffle), Some("Играть по порядку"));
        assert_eq!(name(&off, Cmd::Pin), Some("Закрепить окно"));
        assert_eq!(name(&on, Cmd::Pin), Some("Открепить окно"));
        // Подпись аккаунта тоже ищется.
        assert_eq!(
            names(&find("плюс", &on)),
            ["# Аккаунт", "Выйти из аккаунта"]
        );
        assert!(find("плюс", &off).is_empty());
    }

    #[test]
    fn the_visualizer_group_lists_every_effect_and_marks_the_current() {
        let state = State {
            effect: EffectKind::Silhouette,
            ..State::default()
        };
        let found = find("эффект", &state);
        assert_eq!(
            names(&found),
            [
                "# Визуализатор",
                "Следующий эффект",
                "Предыдущий эффект",
                "Эквалайзер",
                "Силуэт",
                "Осциллограф"
            ]
        );
        let now: Vec<Cmd> = found
            .iter()
            .filter_map(|f| match f {
                Found::Command(e) if e.now => Some(e.cmd),
                _ => None,
            })
            .collect();
        assert_eq!(now, [Cmd::Effect(EffectKind::Silhouette)]);
        // Название группы тоже ищется: «визуал» показывает всю группу.
        assert_eq!(find("визуал", &state), found);
    }

    #[test]
    fn groups_go_in_the_order_of_the_brief() {
        let names: Vec<&str> = Group::ALL.iter().map(|g| g.name()).collect();
        assert_eq!(
            names,
            [
                "Воспроизведение",
                "Музыка",
                "Окно",
                "Визуализатор",
                "Глобальные сочетания",
                "Аккаунт"
            ]
        );
    }

    #[test]
    fn nothing_found_is_empty() {
        assert!(find("абракадабра", &State::default()).is_empty());
    }
}
