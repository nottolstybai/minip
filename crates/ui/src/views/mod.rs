//! Части карточки. Каждая — отдельное представление gpui: карточка вставляет их
//! кэшированными, и перерисовывается только та часть, у которой что-то изменилось.
//! `chip` — не часть, а чипы клавиш, общие для частей.

pub mod chip;
pub mod glow;
pub mod hero;
pub mod line;
pub mod list;
pub mod login;
pub mod lyrics;
pub mod title;
pub mod toast;
pub mod viz;
