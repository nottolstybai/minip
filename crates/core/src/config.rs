//! Файлы приложения: папка настроек, постоянный id устройства, сохранённый вход
//! и настройки.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::PathBuf;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::Result;
use crate::hotkey::Action;
use crate::visual::EffectKind;

const DEVICE_FILE: &str = "device";
const TOKEN_FILE: &str = "token.json";
const SETTINGS_FILE: &str = "settings.json";
const SETTINGS_TMP: &str = "settings.json.tmp";

/// Папка настроек: `%APPDATA%\minip\config` на Windows,
/// `~/Library/Application Support/minip` на macOS, `~/.config/minip` на Linux.
pub fn dir() -> PathBuf {
    directories::ProjectDirs::from("", "", crate::APP_NAME)
        .map(|d| d.config_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from(".").join(crate::APP_NAME))
}

/// Перенести папку настроек старого имени программы, yminip (вход, id устройства,
/// настройки), под новое, чтобы не входить заново. Если новая папка уже есть, ничего
/// не делает.
pub fn migrate_old_name() {
    let new = dir();
    if new.exists() {
        return;
    }
    let Some(old) =
        directories::ProjectDirs::from("", "", "yminip").map(|d| d.config_dir().to_path_buf())
    else {
        return;
    };
    if !old.exists() {
        return;
    }
    if let Some(parent) = new.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::rename(&old, &new).is_ok()
        && let Some(old_parent) = old.parent()
    {
        // На Windows от старого имени остаётся пустая папка %APPDATA%\yminip.
        let _ = std::fs::remove_dir(old_parent);
    }
}

/// Постоянный id устройства (32 hex-символа). Яндекс показывает устройство в списке
/// входов аккаунта, поэтому id не должен меняться ни между запусками, ни внутри одного
/// (даже если папка настроек недоступна для записи).
pub fn device_id() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(load_or_create_device_id)
}

fn load_or_create_device_id() -> String {
    let path = dir().join(DEVICE_FILE);
    if let Ok(id) = std::fs::read_to_string(&path) {
        let id = id.trim();
        if id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit()) {
            return id.to_string();
        }
    }
    // RandomState берёт случайные ключи у системы: этого хватает для id устройства.
    let mut id = String::with_capacity(32);
    for _ in 0..2 {
        let mut h = RandomState::new().build_hasher();
        h.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos(),
        );
        id.push_str(&format!("{:016x}", h.finish()));
    }
    let _ = std::fs::create_dir_all(dir());
    let _ = std::fs::write(&path, &id);
    id
}

/// Сохранённый вход.
#[derive(Clone, Serialize, Deserialize)]
pub struct SavedToken {
    pub access: String,
    pub refresh: Option<String>,
    /// Когда токен истекает, секунды Unix.
    pub expires_at: Option<u64>,
}

/// Без самих токенов: Debug попадает в логи.
impl std::fmt::Debug for SavedToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SavedToken")
            .field("expires_at", &self.expires_at)
            .finish_non_exhaustive()
    }
}

/// Вход лежит файлом в папке настроек. Системное хранилище (Диспетчер учётных
/// данных, Связка ключей) задумано, но не сделано.
pub fn load_token() -> Option<SavedToken> {
    let text = std::fs::read_to_string(dir().join(TOKEN_FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn save_token(token: &SavedToken) -> Result<()> {
    std::fs::create_dir_all(dir())?;
    std::fs::write(dir().join(TOKEN_FILE), serde_json::to_string_pretty(token)?)?;
    Ok(())
}

pub fn clear_token() {
    let _ = std::fs::remove_file(dir().join(TOKEN_FILE));
}

/// Настройки, которые меняет пользователь или само приложение.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Сочетание «показать / скрыть»; None — по умолчанию ([`crate::hotkey::DEFAULT`]).
    pub hotkey: Option<String>,
    /// Свои сочетания для управления музыкой; по умолчанию нет (есть медиаклавиши).
    pub hotkey_play_pause: Option<String>,
    pub hotkey_next: Option<String>,
    pub hotkey_previous: Option<String>,
    /// Лайк, дизлайк и громкость без окна; по умолчанию не назначены.
    pub hotkey_like: Option<String>,
    pub hotkey_dislike: Option<String>,
    pub hotkey_volume_up: Option<String>,
    pub hotkey_volume_down: Option<String>,
    /// Где окно было в последний раз: левый верхний угол. На Windows — физические
    /// пиксели экрана, на macOS — точки.
    pub window: Option<[i32; 2]>,
    /// Эффект визуализатора, [`EffectKind::id`]. Строка, а не перечисление: имя
    /// из будущей версии не должно ломать чтение остальных настроек.
    pub effect: Option<String>,
    /// Громкость от 0 до 1; не задана — полная.
    pub volume: Option<f32>,
    /// Перемешивать «Мне нравится», плейлисты и результаты поиска.
    pub shuffle: Option<bool>,
    /// Окно закреплено: не прячется, когда уходишь в другое.
    pub pinned: Option<bool>,
    /// Свои сочетания клавиш карточки: id команды → сочетание («ctrl l», «alt shift right»).
    /// Пустая строка — сочетание убрано. Команды, которых здесь нет, — со своими по умолчанию.
    pub keys: std::collections::BTreeMap<String, String>,
}

impl Settings {
    /// Сочетание для действия; у «показать / скрыть» оно есть всегда.
    pub fn hotkey(&self, action: Action) -> Option<&str> {
        match action {
            Action::ToggleWindow => Some(self.hotkey.as_deref().unwrap_or(crate::hotkey::DEFAULT)),
            Action::PlayPause => self.hotkey_play_pause.as_deref(),
            Action::Next => self.hotkey_next.as_deref(),
            Action::Previous => self.hotkey_previous.as_deref(),
            Action::Like => self.hotkey_like.as_deref(),
            Action::Dislike => self.hotkey_dislike.as_deref(),
            Action::VolumeUp => self.hotkey_volume_up.as_deref(),
            Action::VolumeDown => self.hotkey_volume_down.as_deref(),
        }
    }

    /// Какое другое действие уже занимает это сочетание.
    pub fn conflict(&self, action: Action, spec: &str) -> Option<Action> {
        Action::ALL.into_iter().find(|&other| {
            other != action
                && self
                    .hotkey(other)
                    .is_some_and(|s| crate::hotkey::same(s, spec))
        })
    }

    pub fn set_hotkey(&mut self, action: Action, spec: Option<String>) {
        *match action {
            Action::ToggleWindow => &mut self.hotkey,
            Action::PlayPause => &mut self.hotkey_play_pause,
            Action::Next => &mut self.hotkey_next,
            Action::Previous => &mut self.hotkey_previous,
            Action::Like => &mut self.hotkey_like,
            Action::Dislike => &mut self.hotkey_dislike,
            Action::VolumeUp => &mut self.hotkey_volume_up,
            Action::VolumeDown => &mut self.hotkey_volume_down,
        } = spec;
    }

    /// Эффект визуализатора; не задан или незнакомый — по умолчанию.
    pub fn effect(&self) -> EffectKind {
        self.effect
            .as_deref()
            .and_then(EffectKind::from_id)
            .unwrap_or_default()
    }

    /// Громкость от 0 до 1; не задана или испорчена при ручной правке — полная.
    pub fn volume(&self) -> f32 {
        self.volume
            .filter(|v| v.is_finite())
            .map_or(1.0, |v| v.clamp(0.0, 1.0))
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle.unwrap_or(false)
    }

    pub fn pinned(&self) -> bool {
        self.pinned.unwrap_or(false)
    }
}

/// Прочитать настройки. Ok(None) — файла нет; Err — файл испорчен (например, опечатка
/// при ручной правке): такой файл нельзя молча затирать настройками по умолчанию.
fn read_settings() -> Result<Option<Settings>> {
    match std::fs::read_to_string(dir().join(SETTINGS_FILE)) {
        Ok(text) => Ok(Some(serde_json::from_str(&text)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// Настройки для запуска: при любой беде с файлом — по умолчанию.
pub fn load_settings() -> Settings {
    read_settings().ok().flatten().unwrap_or_default()
}

/// Поменять в файле одно поле, не трогая остальные: файл могли поправить руками,
/// пока плеер работал. Если файл испорчен — пишем `current` (с которыми плеер работает)
/// с этим изменением.
pub fn update_settings(current: &Settings, change: impl Fn(&mut Settings)) -> Result<()> {
    let mut s = read_settings()
        .ok()
        .flatten()
        .unwrap_or_else(|| current.clone());
    change(&mut s);
    save_settings(&s)
}

/// Записать через временный файл: оборванная запись не оставит полфайла.
fn save_settings(s: &Settings) -> Result<()> {
    std::fs::create_dir_all(dir())?;
    let tmp = dir().join(SETTINGS_TMP);
    std::fs::write(&tmp, serde_json::to_string_pretty(s)?)?;
    std::fs::rename(&tmp, dir().join(SETTINGS_FILE))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_combo_taken_by_another_action_is_a_conflict() {
        let s = Settings {
            hotkey_next: Some("control+alt+KeyN".into()),
            ..Settings::default()
        };
        assert_eq!(
            s.conflict(Action::PlayPause, "alt+control+KeyN"),
            Some(Action::Next)
        );
        // Своё же сочетание конфликтом не считается.
        assert_eq!(s.conflict(Action::Next, "control+alt+KeyN"), None);
        // «Показать / скрыть» занимает сочетание по умолчанию, даже если в файле пусто.
        assert_eq!(
            s.conflict(Action::PlayPause, crate::hotkey::DEFAULT),
            Some(Action::ToggleWindow)
        );
    }

    #[test]
    fn old_settings_files_read_with_full_volume_and_no_shuffle() {
        let s: Settings = serde_json::from_str(r#"{ "effect": "bars" }"#).unwrap();
        assert_eq!(s.volume(), 1.0);
        assert!(!s.shuffle());
        assert!(!s.pinned());
        let s: Settings = serde_json::from_str(r#"{ "volume": 7.0, "shuffle": true }"#).unwrap();
        assert_eq!(s.volume(), 1.0, "громче полной не бывает");
        assert!(s.shuffle());
    }
}
