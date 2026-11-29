//! Воспроизведение, «Моя волна», поиск и звуковое устройство.

use std::sync::Arc;
use std::time::Duration;

use crate::api::WaveBatch;
use crate::audio::Start;
use crate::cover::Cover;
use crate::model::Track;
use crate::{ErrorKind, Result};

use super::{
    Audio, COVER_SIZE, Changes, Controller, DEBOUNCE, DEVICE_RETRIES, DEVICE_RETRY, Job, Notice,
    PREV_RESTARTS_AFTER, Playback, Signal, Source, Ticket, Timer, WAVE_RECENT, WAVE_REFILL, Wave,
};

impl<A: Audio> Controller<A> {
    // ——— Воспроизведение ———

    /// Трек у плеера: играет или стоит на паузе.
    pub(super) fn audible(&self) -> bool {
        matches!(self.playback, Playback::Playing | Playback::Paused)
    }

    /// Играть трек с этого места порядка игры. Старый замолкает сразу, а не доигрывает,
    /// пока грузится новый.
    pub(super) fn play_at(&mut self, pos: usize) {
        let Some(api) = self.api.clone() else {
            return;
        };
        let Some((id, cover)) = self
            .queue
            .at(pos)
            .map(|t| (t.id.clone(), t.cover_url(COVER_SIZE)))
        else {
            return;
        };
        // Устройство не открылось раньше (или пропало) — пробуем снова.
        if self.audio.is_none() {
            self.open_player();
        }
        if let Some(a) = &self.audio {
            a.stop();
        }
        self.queue.set_pos(pos);
        self.sync_lyrics();
        self.ticket.0 += 1;
        let ticket = self.ticket;
        self.playback = Playback::Loading;
        self.held = Duration::ZERO;
        self.resume = None;
        self.mark(Changes::PLAYBACK | Changes::QUEUE | Changes::MEDIA_TRACK);
        self.job(Job::Load {
            ticket,
            api,
            track_id: id,
        });
        match cover {
            Some(url) => self.job(Job::Cover { ticket, url }),
            None => self.reset_cover(),
        }
        self.wave_refill();
    }

    /// Новая очередь вместо волны: волна и её запуск отменяются, играет трек `start`.
    pub(super) fn play_queue(&mut self, tracks: Vec<Track>, source: Source, start: usize) {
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

    pub(super) fn loaded(&mut self, ticket: Ticket, res: Result<A::Track>) {
        // Трек сменили, пока этот грузился: выброшенный трек отменяет свою закачку.
        if ticket != self.ticket || self.playback != Playback::Loading {
            return;
        }
        // После переоткрытия устройства — тот же трек с того же места и в том же
        // состоянии; для волны это не новый старт.
        let resume = self.resume.take();
        let Some(audio) = &self.audio else {
            // Звукового устройства нет: не висеть в загрузке.
            self.playback = Playback::Idle;
            self.mark(Changes::PLAYBACK | Changes::MEDIA_PLAYBACK);
            self.set_notice(Some(Notice::Failed(ErrorKind::Audio)));
            return;
        };
        let start = resume.unwrap_or_default();
        let sink = self.sink.clone();
        let played = res.and_then(|t| audio.play(t, start, move || sink(Signal::Ended(ticket))));
        match played {
            Ok(()) => {
                self.playback = if start.paused {
                    Playback::Paused
                } else {
                    Playback::Playing
                };
                self.device_retries = DEVICE_RETRIES;
                self.set_notice(None);
                self.mark(Changes::PLAYBACK | Changes::MEDIA_PLAYBACK);
                if resume.is_none() {
                    self.wave_started_track();
                }
            }
            Err(e) if e.kind == ErrorKind::Auth => self.fail(e),
            Err(e) => {
                self.log(e);
                self.set_notice(Some(Notice::TrackFailed));
                self.advance();
            }
        }
    }

    pub(super) fn cover_ready(&mut self, ticket: Ticket, res: Result<Arc<Cover>>) {
        if ticket != self.ticket {
            return;
        }
        match res {
            Ok(cover) => {
                self.cover = Some(cover);
                self.mark(Changes::COVER);
            }
            Err(e) => {
                self.log(e);
                self.reset_cover();
            }
        }
    }

    fn reset_cover(&mut self) {
        if self.cover.take().is_some() {
            self.mark(Changes::COVER);
        }
    }

    /// «Вперёд»: следующий трек, а волне — отзыв, что этот пропущен.
    pub(super) fn skip(&mut self) {
        if self.queue.pos().is_none() {
            return;
        }
        self.wave_skipped();
        self.advance();
    }

    /// Следующий трек, а если очередь кончилась — тишина (волна догрузит и продолжит).
    pub(super) fn advance(&mut self) {
        match self.queue.pos() {
            Some(pos) if self.queue.has_next() => self.play_at(pos + 1),
            _ => self.stop_at_end(),
        }
    }

    /// Очередь кончилась. Последний трек остаётся в медиапанели, на паузе: между
    /// пакетами волны она не мигает.
    fn stop_at_end(&mut self) {
        if let Some(a) = &self.audio {
            if self.audible() {
                self.held = a.position();
            }
            a.stop();
        }
        // Грузившийся трек больше не нужен: его загрузка ничего не запустит.
        self.ticket.0 += 1;
        self.playback = Playback::Idle;
        self.resume = None;
        self.mark(Changes::PLAYBACK | Changes::MEDIA_PLAYBACK);
        self.wave_refill();
    }

    pub(super) fn toggle(&mut self) {
        match self.playback {
            Playback::Playing | Playback::Paused => {
                let pause = self.playback == Playback::Playing;
                if let Some(a) = &self.audio {
                    a.set_paused(pause);
                }
                self.playback = if pause {
                    Playback::Paused
                } else {
                    Playback::Playing
                };
                self.mark(Changes::PLAYBACK | Changes::MEDIA_PLAYBACK);
            }
            // Очередь кончилась — сыграть последний трек снова; ничего нет — волна
            // (если она уже не запускается).
            Playback::Idle => match self.queue.pos() {
                Some(pos) => self.play_at(pos),
                None if !self.wave_starting => self.start_wave(),
                None => {}
            },
            Playback::Loading => {}
        }
    }

    pub(super) fn prev(&mut self) {
        let Some(pos) = self.queue.pos() else {
            return;
        };
        let audible = self.audible();
        // Позиция — у плеера: часы интерфейса у скрытого окна стоят.
        if pos > 0 && !(audible && self.position() >= PREV_RESTARTS_AFTER) {
            self.play_at(pos - 1);
        } else if audible {
            self.seek(Duration::ZERO);
        } else {
            self.play_at(pos);
        }
    }

    pub(super) fn seek(&mut self, to: Duration) {
        if !self.audible() {
            return;
        }
        let Some(a) = &self.audio else {
            return;
        };
        let length = self
            .queue
            .current()
            .map_or(to, |t| Duration::from_millis(t.duration_ms));
        a.seek(to.min(length));
        // На паузе часы интерфейса не тикают: им нужно знать о перемотке.
        self.mark(Changes::PLAYBACK | Changes::MEDIA_PLAYBACK);
    }

    pub(super) fn seek_by(&mut self, secs: i32) {
        let now = self.position().as_secs_f64();
        let to = (now + f64::from(secs)).max(0.0);
        self.seek(Duration::from_secs_f64(to));
    }

    // ——— «Моя волна» ———

    pub(super) fn start_wave(&mut self) {
        let Some(api) = self.api.clone() else {
            return;
        };
        self.wave_starting = true;
        self.wave_seq += 1;
        // «Мне нравится» или плейлист, запрошенные раньше, уже не нужны.
        self.play_seq += 1;
        self.set_notice(None);
        self.job(Job::WaveStart {
            seq: self.wave_seq,
            api,
        });
        self.mark(Changes::WAVE);
    }

    pub(super) fn wave_started(&mut self, seq: u64, res: Result<WaveBatch>) {
        if seq != self.wave_seq {
            return;
        }
        self.wave_starting = false;
        self.mark(Changes::WAVE);
        match res {
            Ok(batch) => {
                self.wave = Some(Wave::new(batch.session_id, batch.batch_id));
                self.queue
                    .replace(batch.tracks, Source::Wave, 0, false, &mut self.rng);
                self.mark(Changes::QUEUE);
                self.play_at(0);
            }
            Err(e) => self.fail(e),
        }
    }

    /// Очередь волны подходит к концу: попросить у сервера следующий пакет.
    pub(super) fn wave_refill(&mut self) {
        let (Some(wave), Some(api)) = (&mut self.wave, &self.api) else {
            return;
        };
        if wave.fetching || self.queue.pos().is_none() || self.queue.left() >= WAVE_REFILL {
            return;
        }
        wave.fetching = true;
        let job = Job::WaveMore {
            seq: self.wave_seq,
            api: api.clone(),
            session: wave.session.clone(),
            recent: self.queue.recent_ids(WAVE_RECENT),
        };
        self.job(job);
    }

    pub(super) fn wave_more(&mut self, seq: u64, res: Result<WaveBatch>) {
        if seq != self.wave_seq {
            return;
        }
        let Some(wave) = &mut self.wave else {
            return;
        };
        match res {
            Ok(batch) if batch.session_id == wave.session => {
                wave.fetching = false;
                // Очередь уже кончилась и ждала пакет: продолжаем.
                let waiting = self.playback == Playback::Idle && self.queue.at_end();
                wave.batches.push((self.queue.len(), batch.batch_id));
                self.queue.extend(batch.tracks);
                self.mark(Changes::QUEUE);
                if waiting {
                    self.advance();
                }
            }
            // Пакет другой сессии — не наш.
            Ok(_) => {}
            // Не страшно: попробуем снова на следующем треке.
            Err(e) => {
                wave.fetching = false;
                self.log(e);
            }
        }
    }

    // ——— Поиск ———

    pub(super) fn set_query(&mut self, query: String) {
        self.search.query = query;
        self.search_seq += 1;
        self.after(DEBOUNCE, Timer::Debounce(self.search_seq));
        self.mark(Changes::SEARCH);
    }

    /// Искать сразу: ждущий таймер паузы в печати больше не нужен.
    pub(super) fn search_now(&mut self) {
        self.search_seq += 1;
        self.run_search();
    }

    pub(super) fn run_search(&mut self) {
        let query = self.search.query.trim().to_string();
        match self.api.clone() {
            Some(api) if !query.is_empty() => {
                self.search.searching = true;
                self.job(Job::Search {
                    seq: self.search_seq,
                    api,
                    query,
                });
            }
            _ => {
                self.search.searching = false;
                self.search.results.clear();
            }
        }
        self.mark(Changes::SEARCH);
    }

    pub(super) fn searched(&mut self, seq: u64, res: Result<Vec<Track>>) {
        if seq != self.search_seq {
            return;
        }
        self.search.searching = false;
        self.mark(Changes::SEARCH);
        match res {
            Ok(tracks) => {
                self.search.results = tracks.into_iter().filter(|t| t.available).collect();
                self.set_notice(None);
            }
            Err(e) => self.fail(e),
        }
    }

    /// Играть результат поиска: очередь — все результаты.
    pub(super) fn play_result(&mut self, i: usize) {
        if i >= self.search.results.len() || self.api.is_none() {
            return;
        }
        let tracks = self.search.results.clone();
        let query = self.search.query.trim().to_string();
        // «Мне нравится» или плейлист, запрошенные раньше, уже не нужны.
        self.play_seq += 1;
        self.play_queue(tracks, Source::Search { query }, i);
    }

    // ——— Звуковое устройство ———

    /// Открыть звуковое устройство. Сообщение о его потере придёт с текущим номером.
    pub(super) fn open_player(&mut self) {
        // Старый плеер выбрасываем до открытия нового: он держит устройство.
        self.audio = None;
        self.device_seq += 1;
        let seq = self.device_seq;
        let sink = self.sink.clone();
        match (self.open)(Box::new(move || sink(Signal::DeviceLost(seq)))) {
            Ok(audio) => {
                audio.set_volume(self.volume);
                audio.set_analysis(self.visible);
                self.audio = Some(audio);
                self.mark(Changes::DEVICE);
            }
            Err(e) => {
                let kind = e.kind;
                self.log(e);
                self.set_notice(Some(Notice::Failed(kind)));
            }
        }
    }

    /// Устройство пропало или сменилось (наушники): открыть заново и продолжить трек
    /// с того же места и в том же состоянии.
    pub(super) fn device_lost(&mut self) {
        if self.audible() {
            // Место берём один раз, у старого плеера: дальше он позицию не считает.
            if self.resume.is_none() {
                let at = self.audio.as_ref().map_or(self.held, A::position);
                self.resume = Some(Start {
                    at,
                    paused: self.playback == Playback::Paused,
                });
            }
            // Пока звука нет, честно показываем загрузку, а не «играет».
            self.playback = Playback::Loading;
            self.mark(Changes::PLAYBACK);
        }
        self.reopen();
    }

    /// Открыть устройство заново. Не вышло — попробовать позже, а когда попытки
    /// кончатся — тишина и сообщение.
    pub(super) fn reopen(&mut self) {
        self.open_player();
        if self.audio.is_none() {
            // Устройства пока нет (наушники ещё подключаются): попробуем позже.
            if self.device_retries > 0 {
                self.device_retries -= 1;
                self.after(DEVICE_RETRY, Timer::DeviceRetry(self.device_seq));
            } else {
                self.resume = None;
                if self.playback == Playback::Loading {
                    self.ticket.0 += 1;
                    self.playback = Playback::Idle;
                    self.mark(Changes::PLAYBACK | Changes::MEDIA_PLAYBACK);
                }
                self.set_notice(Some(Notice::Failed(ErrorKind::Audio)));
            }
            return;
        }
        // Трек грузится заново; play_at забывает место, поэтому возвращаем его.
        if let (Playback::Loading, Some(pos)) = (self.playback, self.queue.pos()) {
            let resume = self.resume.take();
            self.play_at(pos);
            self.resume = resume;
        }
    }
}
