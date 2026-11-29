//! Звуковое устройство и хранилище с точки зрения контроллера: трейты, чтобы
//! в тестах подменять настоящие звук и файлы.

use std::time::Duration;

use crate::Result;
use crate::audio::{Loaded, Player, SampleRing, Start};
use crate::config::{self, SavedToken, Settings};

/// Плеер. Всё, кроме открытия: устройство открывает фабрика, которую дают
/// контроллеру при создании.
pub trait Audio {
    /// Трек, готовый к игре.
    type Track: Send + 'static;

    /// Играть трек с места `start`. `on_end` — из потока звука, когда трек доиграл.
    fn play(
        &self,
        track: Self::Track,
        start: Start,
        on_end: impl FnOnce() + Send + 'static,
    ) -> Result<()>;
    fn stop(&self);
    fn set_paused(&self, paused: bool);
    fn position(&self) -> Duration;
    fn seek(&self, to: Duration);
    /// Считать ли спектр: скрытому окну он не нужен.
    fn set_analysis(&self, on: bool);
    /// Громкость от 0 до 1.
    fn set_volume(&self, level: f32);
    /// Семплы для визуализатора.
    fn samples(&self) -> &SampleRing;
}

impl Audio for Player {
    type Track = Loaded;

    fn play(
        &self,
        track: Loaded,
        start: Start,
        on_end: impl FnOnce() + Send + 'static,
    ) -> Result<()> {
        Player::play(self, track, start, on_end)
    }

    fn stop(&self) {
        Player::stop(self);
    }

    fn set_paused(&self, paused: bool) {
        Player::set_paused(self, paused);
    }

    fn position(&self) -> Duration {
        Player::position(self)
    }

    fn seek(&self, to: Duration) {
        Player::seek(self, to);
    }

    fn set_analysis(&self, on: bool) {
        Player::set_analysis(self, on);
    }

    fn set_volume(&self, level: f32) {
        Player::set_volume(self, level);
    }

    fn samples(&self) -> &SampleRing {
        Player::samples(self)
    }
}

/// Что контроллер сохраняет между запусками.
pub trait Store {
    fn save_token(&mut self, token: &SavedToken) -> Result<()>;
    fn clear_token(&mut self);
    /// Громкость и перемешивание.
    fn save_playback(&mut self, volume: f32, shuffle: bool) -> Result<()>;
}

/// Хранилище в папке настроек. В файле меняются только свои поля.
pub struct ConfigStore {
    /// Настройки, с которыми плеер работает: они пишутся, если файл испорчен.
    settings: Settings,
}

impl ConfigStore {
    pub fn new(settings: Settings) -> Self {
        Self { settings }
    }
}

impl Store for ConfigStore {
    fn save_token(&mut self, token: &SavedToken) -> Result<()> {
        config::save_token(token)
    }

    fn clear_token(&mut self) {
        config::clear_token();
    }

    fn save_playback(&mut self, volume: f32, shuffle: bool) -> Result<()> {
        self.settings.volume = Some(volume);
        self.settings.shuffle = Some(shuffle);
        config::update_settings(&self.settings, |s| {
            s.volume = Some(volume);
            s.shuffle = Some(shuffle);
        })
    }
}
