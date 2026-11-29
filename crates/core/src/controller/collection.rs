//! Своя коллекция: лайки и дизлайки, «Мне нравится», плейлисты и отзывы волне.

use std::sync::Arc;

use crate::cover::Cover;
use crate::model::{Playlist, Track, WaveEvent};
use crate::{ErrorKind, Result};

use super::{Audio, Changes, Controller, Job, Notice, Playback, Rating, Source};

/// `id` из «id:альбом»: лайки сверяются по треку, альбом не важен.
fn plain(full: &str) -> String {
    full.split(':').next().unwrap_or(full).to_string()
}

/// Секунды с точностью до десятой: серверу больше не нужно.
fn secs(ms: f64) -> f64 {
    (ms / 100.0).round() / 10.0
}

impl<A: Audio> Controller<A> {
    fn uid(&self) -> Option<String> {
        self.account.as_ref().map(|a| a.uid.clone())
    }

    // ——— Лайки и дизлайки ———

    /// Какие треки лайкнуты и дизлайкнуты: зовётся, как только известен uid.
    pub(super) fn fetch_ratings(&mut self) {
        let (Some(api), Some(uid)) = (self.api.clone(), self.uid()) else {
            return;
        };
        self.job(Job::Ratings {
            seq: self.api_seq,
            api,
            uid,
        });
    }

    pub(super) fn ratings_ready(&mut self, seq: u64, res: Result<(Vec<String>, Vec<String>)>) {
        if seq != self.api_seq || self.api.is_none() {
            return;
        }
        match res {
            Ok((liked, disliked)) => {
                self.liked = liked.iter().map(|id| plain(id)).collect();
                self.disliked = disliked.iter().map(|id| plain(id)).collect();
                self.mark(Changes::LIKES);
            }
            Err(e) if e.kind == ErrorKind::Auth => self.fail(e),
            // Без списка сердце просто пустое: только в лог.
            Err(e) => self.log(e),
        }
    }

    fn rating_of(&self, id: &str) -> Rating {
        if self.liked.contains(id) {
            Rating::Liked
        } else if self.disliked.contains(id) {
            Rating::Disliked
        } else {
            Rating::None
        }
    }

    fn set_rating(&mut self, id: &str, r: Rating) {
        self.liked.remove(id);
        self.disliked.remove(id);
        match r {
            Rating::Liked => self.liked.insert(id.to_string()),
            Rating::Disliked => self.disliked.insert(id.to_string()),
            Rating::None => false,
        };
        self.mark(Changes::LIKES);
    }

    /// Сразу показать новую отметку и отправить её на сервер.
    fn rate(&mut self, track: Track, to: Rating) -> bool {
        let (Some(api), Some(uid)) = (self.api.clone(), self.uid()) else {
            return false;
        };
        let from = self.rating_of(&track.id);
        if from == to {
            return true;
        }
        self.set_rating(&track.id, to);
        self.rate_seq += 1;
        self.job(Job::Rate {
            seq: self.api_seq,
            rate: self.rate_seq,
            api,
            uid,
            track,
            from,
            to,
        });
        true
    }

    pub(super) fn toggle_like(&mut self) {
        let Some(track) = self.queue.current().cloned() else {
            return;
        };
        let liked = self.rating_of(&track.id) == Rating::Liked;
        let full = track.full_id();
        let to = if liked { Rating::None } else { Rating::Liked };
        if self.rate(track, to) {
            self.wave_send(if liked {
                WaveEvent::Unliked { track_id: full }
            } else {
                WaveEvent::Liked { track_id: full }
            });
        }
    }

    /// Дизлайк текущему треку (лайк при этом снимается) и следующий трек.
    pub(super) fn dislike(&mut self) {
        let Some(track) = self.queue.current().cloned() else {
            return;
        };
        let played = secs(self.position().as_millis() as f64);
        let full = track.full_id();
        if !self.rate(track, Rating::Disliked) {
            return;
        }
        self.wave_send(WaveEvent::Disliked {
            track_id: full,
            played,
        });
        self.advance();
    }

    pub(super) fn rated(
        &mut self,
        seq: u64,
        rate: u64,
        track_id: String,
        from: Rating,
        res: Result<()>,
    ) {
        if seq != self.api_seq {
            return;
        }
        let Err(e) = res else {
            return;
        };
        // Откатываем, только если трек с тех пор не отмечали снова: иначе на экране
        // уже более новое желание человека.
        if rate == self.rate_seq && e.kind != ErrorKind::Auth {
            self.set_rating(&track_id, from);
        }
        self.fail(e);
    }

    // ——— Свои плейлисты ———

    pub(super) fn load_own(&mut self) {
        if self.api.is_none() || self.own.loading {
            return;
        }
        self.own.loading = true;
        self.own.failed = false;
        self.mark(Changes::OWN);
        // Без uid запрос уйдёт, когда придёт аккаунт.
        self.fetch_own();
    }

    pub(super) fn fetch_own(&mut self) {
        let (Some(api), Some(uid)) = (self.api.clone(), self.uid()) else {
            return;
        };
        self.own_seq += 1;
        self.job(Job::Playlists {
            seq: self.own_seq,
            api,
            uid,
        });
    }

    pub(super) fn playlists_ready(&mut self, seq: u64, res: Result<Vec<Playlist>>) {
        if seq != self.own_seq || self.api.is_none() {
            return;
        }
        self.own.loading = false;
        self.mark(Changes::OWN);
        match res {
            Ok(playlists) => {
                self.own.playlists = playlists;
                self.own.failed = false;
                self.fetch_playlist_covers();
            }
            Err(e) => {
                self.own.failed = true;
                if e.kind == ErrorKind::Auth {
                    self.fail(e);
                } else {
                    // Неудачу показывает сам список (`own().failed`).
                    self.log(e);
                }
            }
        }
    }

    // ——— Играть свою коллекцию ———

    pub(super) fn play_liked(&mut self) {
        let (Some(api), Some(uid)) = (self.api.clone(), self.uid()) else {
            return;
        };
        let seq = self.begin_collection();
        self.job(Job::Liked { seq, api, uid });
    }

    pub(super) fn play_playlist(&mut self, i: usize) {
        let Some(p) = self.own.playlists.get(i) else {
            return;
        };
        let (kind, title) = (p.kind, p.title.clone());
        let (Some(api), Some(uid)) = (self.api.clone(), self.uid()) else {
            return;
        };
        let seq = self.begin_collection();
        self.job(Job::Playlist {
            seq,
            api,
            uid,
            kind,
            title,
        });
    }

    /// Новый запрос коллекции: прошлый и запуск волны больше не нужны. Играющая
    /// волна доигрывает, пока не придут треки.
    fn begin_collection(&mut self) -> u64 {
        self.play_seq += 1;
        if self.wave_starting {
            self.wave_starting = false;
            self.wave_seq += 1;
            self.mark(Changes::WAVE);
        }
        self.set_notice(None);
        self.play_seq
    }

    pub(super) fn collection_ready(&mut self, seq: u64, source: Source, res: Result<Vec<Track>>) {
        if seq != self.play_seq || self.api.is_none() {
            return;
        }
        let tracks: Vec<Track> = match res {
            Ok(t) => t.into_iter().filter(|t| t.available).collect(),
            Err(e) => return self.fail(e),
        };
        if tracks.is_empty() {
            // Играть нечего: очередь не трогаем.
            self.set_notice(Some(Notice::Empty));
            return;
        }
        // Вперемешку — и первый трек случайный, а не всегда самый новый лайк.
        let start = if self.shuffle {
            self.rng.below(tracks.len())
        } else {
            0
        };
        self.queue
            .replace(tracks, source, start, self.shuffle, &mut self.rng);
        self.wave = None;
        self.wave_starting = false;
        self.wave_seq += 1;
        self.mark(Changes::QUEUE | Changes::WAVE);
        if let Some(pos) = self.queue.pos() {
            self.play_at(pos);
        }
    }

    // ——— Отзывы волне ———

    /// Отправить отзыв о текущем треке, если играет волна.
    fn wave_send(&mut self, event: WaveEvent) {
        let (Some(wave), Some(api), Some(pos)) = (&self.wave, &self.api, self.queue.pos()) else {
            return;
        };
        let job = Job::WaveFeedback {
            api: api.clone(),
            session: wave.session.clone(),
            batch: wave.batch_of(pos).to_string(),
            event,
        };
        self.job(job);
    }

    /// Трек волны заиграл.
    pub(super) fn wave_started_track(&mut self) {
        if let Some(t) = self.queue.current() {
            let track_id = t.full_id();
            self.wave_send(WaveEvent::Started { track_id });
        }
    }

    /// Трек волны доиграл до конца.
    pub(super) fn wave_finished(&mut self) {
        if let Some(t) = self.queue.current() {
            let (track_id, played) = (t.full_id(), secs(t.duration_ms as f64));
            self.wave_send(WaveEvent::Finished { track_id, played });
        }
    }

    /// «Вперёд» раньше конца трека. Пока трек грузился, он не звучал — отзыва нет.
    pub(super) fn wave_skipped(&mut self) {
        if !matches!(self.playback, Playback::Playing | Playback::Paused) {
            return;
        }
        let played = secs(self.position().as_millis() as f64);
        if let Some(t) = self.queue.current() {
            let track_id = t.full_id();
            self.wave_send(WaveEvent::Skipped { track_id, played });
        }
    }
}

/// Сколько первых плейлистов получают обложку: на полку больше не влезает.
const SHELF: usize = 8;
/// Сторона обложки плейлиста: плитка на полке — около 60 пикселей.
const SHELF_COVER: u32 = 100;

impl<A: Audio> Controller<A> {
    /// Обложки первых плейлистов, которых ещё нет.
    fn fetch_playlist_covers(&mut self) {
        let wanted: Vec<_> = self
            .own
            .playlists
            .iter()
            .take(SHELF)
            .filter(|p| !self.own.covers.contains_key(&p.kind))
            .filter_map(|p| Some((p.kind, p.cover_url(SHELF_COVER)?)))
            .collect();
        for (kind, url) in wanted {
            self.job(Job::PlaylistCover {
                seq: self.own_seq,
                kind,
                url,
            });
        }
    }

    pub(super) fn playlist_cover_ready(&mut self, seq: u64, kind: u64, res: Result<Arc<Cover>>) {
        if seq != self.own_seq {
            return;
        }
        match res {
            Ok(cover) => {
                self.own.covers.insert(kind, cover);
                self.mark(Changes::OWN);
            }
            // Без обложки плитка покажет значок: только в лог.
            Err(e) => self.log(e),
        }
    }
}
