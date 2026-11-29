//! Текст песни: грузится, только пока интерфейс его показывает.

use std::sync::Arc;

use crate::lyrics::Lyrics;
use crate::{ErrorKind, Result};

use super::{Audio, Changes, Controller, Job, LyricsState};

impl<A: Audio> Controller<A> {
    /// Текст текущего трека. None — его не просили (текст не показывали с тех пор,
    /// как трек заиграл).
    pub fn lyrics(&self) -> Option<&LyricsState> {
        let current = self.current()?;
        match &self.lyrics {
            Some((id, state)) if *id == current.id => Some(state),
            _ => None,
        }
    }

    pub(super) fn show_lyrics(&mut self, show: bool) {
        self.lyrics_wanted = show;
        self.sync_lyrics();
    }

    /// Нужен текст текущего трека, а его нет: запросить. Загруженный (или
    /// отсутствующий) не просим снова; не загрузившийся — просим.
    pub(super) fn sync_lyrics(&mut self) {
        if !self.lyrics_wanted {
            return;
        }
        let (Some(api), Some(track)) = (self.api.clone(), self.current()) else {
            return;
        };
        let id = track.id.clone();
        if let Some((have, state)) = &self.lyrics
            && *have == id
            && !matches!(state, LyricsState::Failed)
        {
            return;
        }
        self.lyrics_seq += 1;
        self.lyrics = Some((id.clone(), LyricsState::Loading));
        self.job(Job::Lyrics {
            seq: self.lyrics_seq,
            api,
            track_id: id,
        });
        self.mark(Changes::LYRICS);
    }

    pub(super) fn lyrics_ready(&mut self, seq: u64, res: Result<Option<Lyrics>>) {
        if seq != self.lyrics_seq || self.lyrics.is_none() {
            return;
        }
        let (state, auth) = match res {
            Ok(Some(l)) => (LyricsState::Ready(Arc::new(l)), None),
            Ok(None) => (LyricsState::Missing, None),
            // Вход не действует: продлить его, как после любого 401.
            Err(e) if e.kind == ErrorKind::Auth => (LyricsState::Failed, Some(e)),
            // Текст — не главное: без сообщения, только в лог. Интерфейс сам
            // напишет, что текст не загрузился.
            Err(e) => {
                self.log(e);
                (LyricsState::Failed, None)
            }
        };
        if let Some((_, s)) = &mut self.lyrics {
            *s = state;
        }
        self.mark(Changes::LYRICS);
        if let Some(e) = auth {
            self.fail(e);
        }
    }
}
