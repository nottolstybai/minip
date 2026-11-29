//! Список на месте шапки: «Твоё», результаты поиска, позже — палитра команд.
//!
//! Список ничего не знает о плеере: что в нём показать и что делать с выбранной
//! строкой, решает карточка. Сам он только рисует строки, держит выбор и прокрутку.

use gpui_kit::*;

use crate::icons;
use crate::look::{DIM, ERROR, Look, REST, TEXT};
use crate::views::chip;

/// Фон выбранной строки.
const SELECTED: Rgba = Rgba {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 0.10,
};
/// Непрозрачность фона списка: под ним виден приглушённый визуализатор.
const GLASS: f32 = 0.88;
/// Строка: наименьшая высота и отступы.
const ROW_HEIGHT: f32 = 42.0;
/// Плитка значка слева и сам значок.
const TILE: f32 = 30.0;
const TILE_ICON: f32 = 16.0;
/// Ширина под длительность: «3:29» и «12:05» встают ровно друг под другом.
const TAIL_WIDTH: f32 = 32.0;

/// Элемент списка.
#[derive(Clone, PartialEq)]
pub enum Item {
    /// Заголовок группы: «ТВОЁ», «ТРЕКИ». Выбрать нельзя.
    Header(SharedString),
    Row(Row),
    /// Одна серая строка без выбора: «Ничего не нашлось».
    Note(SharedString),
}

#[derive(Clone, PartialEq, Default)]
pub struct Row {
    pub title: SharedString,
    /// Вторая строка, мельче и серее.
    pub sub: Option<SharedString>,
    /// Вторая строка — ошибка: красить `look::ERROR`.
    pub sub_is_error: bool,
    /// Плитка со значком слева (данные из `crate::icons`, например `icons::WAVE`).
    pub icon: Option<&'static [u8]>,
    /// Название цветом акцента обложки: «этот трек сейчас играет».
    pub accent: bool,
    /// Справа цветом акцента: «играет», «сейчас».
    pub note: Option<SharedString>,
    /// Справа клавиши-чипы (`crate::views::chip::keys`).
    pub keys: Vec<SharedString>,
    /// Справа серым: длительность «3:29», «не задано».
    pub tail: Option<SharedString>,
}

/// По строке кликнули. Номер — среди строк (`Item::Row`), заголовки не считаются.
pub struct Picked(pub usize);

pub struct List {
    items: Vec<Item>,
    /// Где в `items` лежит каждая строка: номер строки → место.
    places: Vec<usize>,
    /// Заголовки прописными, по месту в `items` (у остальных — пусто): чтобы
    /// не переводить их в прописные на каждой отрисовке.
    caps: Vec<SharedString>,
    selected: Option<usize>,
    scroll: ScrollHandle,
    _look: Subscription,
}

impl EventEmitter<Picked> for List {}

impl List {
    pub fn new(cx: &mut Context<Self>) -> Self {
        // Акцент и фон списка — от обложки.
        let look = cx.observe_global::<Look>(|_, cx| cx.notify());
        Self {
            items: Vec::new(),
            places: Vec::new(),
            caps: Vec::new(),
            selected: None,
            scroll: ScrollHandle::new(),
            _look: look,
        }
    }

    /// Заменить содержимое. Если строк стало меньше, чем номер выбранной, выбрать
    /// последнюю; пустой список — выбора нет.
    pub fn set_items(&mut self, items: Vec<Item>, cx: &mut Context<Self>) {
        if items == self.items {
            return;
        }
        self.places = places(&items);
        self.caps = items
            .iter()
            .map(|item| match item {
                Item::Header(text) => text.to_uppercase().into(),
                _ => SharedString::default(),
            })
            .collect();
        self.items = items;
        let selected = keep_selection(self.selected, self.places.len());
        if selected != self.selected {
            self.selected = selected;
            self.reveal();
        }
        cx.notify();
    }

    /// Что сейчас показано.
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// Следующая строка, не дальше последней.
    pub fn select_next(&mut self, cx: &mut Context<Self>) {
        let row = self.selected.map_or(0, |s| s + 1);
        self.select(row, cx);
    }

    /// Предыдущая строка, не раньше первой.
    pub fn select_prev(&mut self, cx: &mut Context<Self>) {
        let row = self.selected.map_or(0, |s| s.saturating_sub(1));
        self.select(row, cx);
    }

    /// Выбрать строку `row` (за последней — последнюю).
    pub fn select(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(last) = self.places.len().checked_sub(1) else {
            return;
        };
        let row = row.min(last);
        if self.selected == Some(row) {
            return;
        }
        self.selected = Some(row);
        self.reveal();
        cx.notify();
    }

    /// Номер выбранной строки среди строк.
    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub fn rows(&self) -> usize {
        self.places.len()
    }

    /// Прокрутить так, чтобы выбранная строка была видна. У первой строки
    /// показываем и всё, что над ней: заголовок группы.
    fn reveal(&self) {
        match self.selected {
            Some(0) => self.scroll.scroll_to_item(0),
            Some(row) => self.scroll.scroll_to_item(self.places[row]),
            None => {}
        }
    }

    fn row(&self, row: &Row, number: usize, accent: Rgba, cx: &mut Context<Self>) -> Div {
        let selected = self.selected == Some(number);
        let tile = row.icon.map(|data| {
            div()
                .flex_none()
                .size(px(TILE))
                .rounded(px(6.))
                .bg(REST)
                .flex()
                .items_center()
                .justify_center()
                .child(icons::icon(data, TILE_ICON).text_color(accent))
        });
        let text = div()
            .flex_1()
            .min_w(px(0.))
            .flex()
            .flex_col()
            .child(
                div()
                    .text_size(px(15.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if row.accent { accent } else { TEXT })
                    .truncate()
                    .child(row.title.clone()),
            )
            .children(row.sub.clone().map(|sub| {
                div()
                    .text_size(px(12.))
                    .text_color(if row.sub_is_error { ERROR } else { DIM })
                    .truncate()
                    .child(sub)
            }));
        let right = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .text_size(px(12.))
            .text_color(DIM)
            .children(
                row.note
                    .clone()
                    .map(|note| div().text_color(accent).child(note)),
            )
            .children((!row.keys.is_empty()).then(|| chip::keys(row.keys.iter().cloned())))
            .children(
                row.tail
                    .clone()
                    .map(|tail| div().min_w(px(TAIL_WIDTH)).flex().justify_end().child(tail)),
            );

        let mut el = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .min_h(px(ROW_HEIGHT))
            .px(px(10.))
            .py(px(5.))
            .rounded(px(8.))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |list, _: &MouseDownEvent, _, cx| {
                    list.select(number, cx);
                    cx.emit(Picked(number));
                }),
            )
            .children(tile)
            .child(text)
            .child(right);
        if selected {
            el = el.bg(SELECTED);
        }
        el
    }
}

impl Render for List {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = cx.global::<Look>();
        let accent = look.accent();
        let bg = Rgba {
            a: GLASS,
            ..look.bg
        };
        let mut number = 0;
        let mut children = Vec::with_capacity(self.items.len());
        for (at, item) in self.items.iter().enumerate() {
            let el = match item {
                Item::Header(_) => div()
                    .flex_none()
                    .pt(px(8.))
                    .px(px(10.))
                    .pb(px(3.))
                    .text_size(px(11.))
                    .text_color(DIM)
                    .truncate()
                    .child(self.caps[at].clone()),
                Item::Row(row) => {
                    let el = self.row(row, number, accent, cx);
                    number += 1;
                    el
                }
                Item::Note(text) => div()
                    .flex_none()
                    .py(px(14.))
                    .px(px(10.))
                    .text_color(DIM)
                    .child(text.clone()),
            };
            children.push(el);
        }
        div()
            .id("list")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .bg(bg)
            .flex()
            .flex_col()
            .gap(px(2.))
            // 6 — отступ области списка, 2 — самого списка (`.c-list` и `.list`
            // в прототипе).
            .pt(px(8.))
            .px(px(8.))
            .pb(px(8.))
            .text_size(px(15.))
            .children(children)
    }
}

/// Где в `items` лежит каждая строка.
fn places(items: &[Item]) -> Vec<usize> {
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| matches!(item, Item::Row(_)))
        .map(|(at, _)| at)
        .collect()
}

/// Выбор после замены содержимого: прежний, если такая строка ещё есть; иначе
/// последняя. Пока ничего не выбрано — первая.
fn keep_selection(selected: Option<usize>, rows: usize) -> Option<usize> {
    let last = rows.checked_sub(1)?;
    Some(selected.unwrap_or(0).min(last))
}

#[cfg(test)]
mod tests {
    // Не `use super::*`: вместе с gpui оттуда пришёл бы его макрос `test`.
    use super::{Item, Row, keep_selection, places};

    fn row(title: &'static str) -> Item {
        Item::Row(Row {
            title: title.into(),
            ..Row::default()
        })
    }

    #[test]
    fn rows_are_numbered_past_headers_and_notes() {
        let items = vec![
            Item::Header("Твоё".into()),
            row("Моя волна"),
            Item::Header("Треки".into()),
            row("a"),
            row("b"),
            Item::Note("…".into()),
        ];
        assert_eq!(places(&items), vec![1, 3, 4]);
        assert!(places(&[Item::Note("Ничего не нашлось".into())]).is_empty());
    }

    #[test]
    fn selection_survives_while_the_row_exists() {
        assert_eq!(keep_selection(Some(2), 5), Some(2));
        assert_eq!(
            keep_selection(Some(7), 3),
            Some(2),
            "строк меньше — последняя"
        );
        assert_eq!(keep_selection(None, 3), Some(0), "не было выбора — первая");
        assert_eq!(
            keep_selection(Some(1), 0),
            None,
            "пустой список — без выбора"
        );
        assert_eq!(keep_selection(None, 0), None);
    }
}
