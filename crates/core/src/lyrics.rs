//! Текст песни: строки по порядку, у синхронного — с отметками времени.
//!
//! Яндекс отдаёт текст двумя видами: LRC (`[мм:сс.сс] строка`) и простым текстом.
//! Сюда приходит уже скачанный текст, сеть — в [`crate::api::Api::lyrics`].

use std::time::Duration;

/// Строка текста.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// С какого места трека звучит строка. None — текст без отметок времени.
    pub at: Option<Duration>,
    /// Пустая — пауза между куплетами (у синхронного — проигрыш).
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Lyrics {
    pub lines: Vec<Line>,
}

impl Lyrics {
    /// Из LRC. Строка может нести несколько отметок (`[00:12.00][00:45.00] припев`):
    /// тогда она звучит несколько раз. Служебные теги (`[ar:…]`) и строки без отметок
    /// пропускаются. None — ни одной строки с отметкой.
    pub fn from_lrc(text: &str) -> Option<Self> {
        let mut lines = Vec::new();
        for raw in text.lines() {
            let (times, words) = lrc_line(raw);
            lines.extend(times.into_iter().map(|at| Line {
                at: Some(at),
                text: words.to_string(),
            }));
        }
        // Повторы одной строки LRC разбросаны по треку: по порядку времени.
        lines.sort_by_key(|l| l.at);
        Self::without_trailing_gaps(lines)
    }

    /// Из простого текста: строка на строку. Подряд идущие пустые строки — одна пауза,
    /// пустые по краям убираются. None — текста нет.
    pub fn from_text(text: &str) -> Option<Self> {
        let mut lines: Vec<Line> = Vec::new();
        for raw in text.lines() {
            let words = raw.trim();
            if words.is_empty() && lines.last().is_none_or(|l| l.text.is_empty()) {
                continue;
            }
            lines.push(Line {
                at: None,
                text: words.to_string(),
            });
        }
        Self::without_trailing_gaps(lines)
    }

    /// С отметками времени: можно подсветить звучащую строку.
    pub fn synced(&self) -> bool {
        self.lines.first().is_some_and(|l| l.at.is_some())
    }

    /// Номер строки, которая звучит на `position`: последняя, чья отметка не позже.
    /// None — до первой строки или у текста нет отметок.
    pub fn current(&self, position: Duration) -> Option<usize> {
        if !self.synced() {
            return None;
        }
        let after = self
            .lines
            .partition_point(|l| l.at.is_some_and(|at| at <= position));
        after.checked_sub(1)
    }

    /// Пустые строки в конце — хвост проигрыша, показывать нечего. None — не осталось
    /// ни одной строки.
    fn without_trailing_gaps(mut lines: Vec<Line>) -> Option<Self> {
        while lines.last().is_some_and(|l| l.text.is_empty()) {
            lines.pop();
        }
        (!lines.is_empty()).then_some(Self { lines })
    }
}

/// Строка LRC: её отметки времени и текст после них. Строка со служебным тегом
/// в начале — без отметок.
fn lrc_line(raw: &str) -> (Vec<Duration>, &str) {
    let mut rest = raw.trim_start();
    let mut times = Vec::new();
    while let Some(tag) = rest.strip_prefix('[') {
        let Some((inside, after)) = tag.split_once(']') else {
            break;
        };
        match timestamp(inside) {
            Some(at) => times.push(at),
            // Служебный тег — вся строка не текст.
            None if times.is_empty() => break,
            None => {}
        }
        rest = after;
    }
    (times, rest.trim())
}

/// `мм:сс`, `мм:сс.сс` или `мм:сс.ссс` — в длительность. Иначе None.
fn timestamp(tag: &str) -> Option<Duration> {
    let (min, sec) = tag.split_once(':')?;
    let min: u64 = min.trim().parse().ok()?;
    let (whole, frac) = sec.split_once('.').unwrap_or((sec, ""));
    let whole: u64 = whole.trim().parse().ok()?;
    if whole >= 60 || !frac.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    // Доли — сколько бы ни было цифр: «.5» — полсекунды, «.05» — пять сотых.
    let millis = format!("{frac:0<3}").get(..3)?.parse::<u64>().ok()?;
    Some(Duration::from_millis((min * 60 + whole) * 1000 + millis))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(ms: u64) -> Option<Duration> {
        Some(Duration::from_millis(ms))
    }

    #[test]
    fn lrc_lines_keep_their_times_and_skip_tags() {
        let l = Lyrics::from_lrc(
            "[ar:Кино]\n[ti:Группа крови]\n[00:31.80] Тёплое место\n[00:40.41] Звёздная пыль\n\
             [01:36.23] \n[01:49.5]И есть чем платить\n[02:00.00] \n",
        )
        .unwrap();
        let got: Vec<_> = l.lines.iter().map(|l| (l.at, l.text.as_str())).collect();
        assert_eq!(
            got,
            [
                (ms(31_800), "Тёплое место"),
                (ms(40_410), "Звёздная пыль"),
                (ms(96_230), ""),
                (ms(109_500), "И есть чем платить"),
            ]
        );
        assert!(l.synced());
    }

    #[test]
    fn a_line_with_several_times_sounds_several_times() {
        let l = Lyrics::from_lrc("[00:10.00][00:30.00] Припев\n[00:20.00] Куплет").unwrap();
        let got: Vec<_> = l.lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(got, ["Припев", "Куплет", "Припев"]);
    }

    #[test]
    fn lrc_without_times_is_no_lyrics() {
        assert_eq!(Lyrics::from_lrc("[ar:Кино]\nпросто текст\n"), None);
        assert_eq!(Lyrics::from_lrc(""), None);
    }

    #[test]
    fn the_current_line_is_the_last_one_already_sung() {
        let l = Lyrics::from_lrc("[00:10.00] a\n[00:20.00] b\n[00:30.00] c").unwrap();
        let at = |s| l.current(Duration::from_secs(s));
        assert_eq!(at(5), None, "до первой строки");
        assert_eq!(at(10), Some(0));
        assert_eq!(at(25), Some(1));
        assert_eq!(at(300), Some(2));
    }

    #[test]
    fn plain_text_keeps_one_gap_between_verses() {
        let l =
            Lyrics::from_text("\n\nТеплое место,\nно улицы ждут\n\n\n\nЗвездная пыль\n\n").unwrap();
        let got: Vec<_> = l.lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(got, ["Теплое место,", "но улицы ждут", "", "Звездная пыль"]);
        assert!(!l.synced());
        assert_eq!(l.current(Duration::from_secs(60)), None);
        assert_eq!(Lyrics::from_text(" \n\n"), None);
    }

    #[test]
    fn timestamps_take_any_number_of_fraction_digits() {
        assert_eq!(timestamp("01:02"), ms(62_000));
        assert_eq!(timestamp("01:02.5"), ms(62_500));
        assert_eq!(timestamp("01:02.05"), ms(62_050));
        assert_eq!(timestamp("01:02.005"), ms(62_005));
        assert_eq!(timestamp("ar:Кино"), None);
        assert_eq!(timestamp("01:75.00"), None);
    }
}
