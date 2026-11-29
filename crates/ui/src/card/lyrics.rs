//! Режим текста песни (Ctrl+T): текст на месте шапки, от визуализатора остаётся
//! шкала трека. У трека без слов на экране обычный плеер.

use gpui_kit::*;
use minip_core::controller::{Command, LyricsState};

use super::Card;

impl Card {
    /// Ctrl+T: включить режим текста или выключить.
    pub(super) fn toggle_lyrics(&mut self, cx: &mut Context<Self>) {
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
    pub(super) fn sync_lyrics_view(&mut self, cx: &mut Context<Self>) {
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
}
