//! Какое сообщение показать в карточке. Место одно, поэтому выбираем самое
//! важное: ошибка плеера, потом не работающее сочетание «показать / скрыть»,
//! потом аккаунт без Плюса.

use minip_core::ErrorKind;
use minip_core::controller::Notice;

/// Насколько сообщение серьёзно: от этого зависит цвет.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Что-то не вышло: красным.
    Error,
    /// К сведению: серым.
    Hint,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub text: String,
    pub tone: Tone,
}

/// Сообщение для человека; None — сказать нечего.
/// `hotkey_problem` — текст ошибки регистрации сочетания «показать / скрыть окно»
/// (его даёт ядро, показывать как есть); `has_plus` — есть ли Плюс (None — аккаунт
/// ещё не загружен).
pub fn pick(
    notice: Option<Notice>,
    hotkey_problem: Option<&str>,
    has_plus: Option<bool>,
) -> Option<Message> {
    if let Some(notice) = notice {
        return Some(error(notice_text(notice)));
    }
    if let Some(problem) = hotkey_problem {
        return Some(error(problem));
    }
    (has_plus == Some(false)).then(|| Message {
        text: "Без Плюса играют только отрывки треков".into(),
        tone: Tone::Hint,
    })
}

fn error(text: &str) -> Message {
    Message {
        text: text.into(),
        tone: Tone::Error,
    }
}

fn notice_text(notice: Notice) -> &'static str {
    match notice {
        Notice::TrackFailed => "Трек не загрузился — играю следующий",
        Notice::Empty => "Здесь пока пусто",
        Notice::Failed(ErrorKind::Audio) => "Нет звука: не получилось открыть устройство",
        Notice::Failed(ErrorKind::Network) => "Нет связи",
        Notice::Failed(ErrorKind::Server) => "Сервер не ответил",
        Notice::Failed(_) => "Не получилось",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn err(text: &str) -> Option<Message> {
        Some(error(text))
    }

    #[test]
    fn player_errors() {
        let cases = [
            (Notice::TrackFailed, "Трек не загрузился — играю следующий"),
            (
                Notice::Failed(ErrorKind::Audio),
                "Нет звука: не получилось открыть устройство",
            ),
            (Notice::Failed(ErrorKind::Network), "Нет связи"),
            (Notice::Failed(ErrorKind::Server), "Сервер не ответил"),
            (Notice::Failed(ErrorKind::Auth), "Не получилось"),
            (Notice::Failed(ErrorKind::Other), "Не получилось"),
        ];
        for (notice, text) in cases {
            assert_eq!(pick(Some(notice), None, None), err(text));
        }
    }

    #[test]
    fn player_error_comes_first() {
        assert_eq!(
            pick(Some(Notice::TrackFailed), Some("занято"), Some(false)),
            err("Трек не загрузился — играю следующий")
        );
    }

    #[test]
    fn then_hotkey_problem_as_is() {
        assert_eq!(
            pick(None, Some("Alt+Space занято"), Some(false)),
            err("Alt+Space занято")
        );
    }

    #[test]
    fn then_no_plus() {
        assert_eq!(
            pick(None, None, Some(false)),
            Some(Message {
                text: "Без Плюса играют только отрывки треков".into(),
                tone: Tone::Hint,
            })
        );
    }

    #[test]
    fn nothing_to_say() {
        assert_eq!(pick(None, None, None), None);
        assert_eq!(pick(None, None, Some(true)), None);
    }
}
