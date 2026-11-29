//! Очередь: треки, какой из них играет, откуда они и в каком порядке их играть.
//!
//! Порядок игры отделён от порядка треков: перемешивание меняет только его, и
//! выключенное перемешивание возвращает исходный порядок с того же трека.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};

use crate::model::Track;

/// Откуда треки в очереди.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// «Моя волна»: сервер подбирает треки и догружает их пакетами.
    Wave,
    /// Результаты поиска по этому запросу.
    Search { query: String },
    /// «Мне нравится».
    Liked,
    /// Свой плейлист: номер у владельца и название для подписи.
    Playlist { kind: u64, title: String },
}

#[derive(Debug, Default)]
pub struct Queue {
    tracks: Vec<Track>,
    /// Порядок игры: номера в `tracks`.
    order: Vec<usize>,
    /// Место в `order`, которое играет (или играло последним).
    pos: Option<usize>,
    source: Option<Source>,
}

impl Queue {
    /// Новая очередь, играть с трека `start`. С перемешиванием `start` играет первым,
    /// остальные — вразброс. Волну не перемешиваем: сервер и так подбирает её на ходу.
    pub fn replace(
        &mut self,
        tracks: Vec<Track>,
        source: Source,
        start: usize,
        shuffle: bool,
        rng: &mut Rng,
    ) {
        self.order = (0..tracks.len()).collect();
        self.tracks = tracks;
        self.source = Some(source);
        self.pos = (start < self.tracks.len()).then_some(start);
        if shuffle {
            self.shuffle(rng);
        }
    }

    pub fn clear(&mut self) {
        self.tracks.clear();
        self.order.clear();
        self.pos = None;
        self.source = None;
    }

    /// Дописать в конец по порядку: следующий пакет волны.
    pub fn extend(&mut self, tracks: Vec<Track>) {
        let from = self.tracks.len();
        self.tracks.extend(tracks);
        self.order.extend(from..self.tracks.len());
    }

    /// Перемешать всё, кроме текущего трека: он остаётся играть и встаёт первым.
    pub fn shuffle(&mut self, rng: &mut Rng) {
        if self.source == Some(Source::Wave) || self.tracks.is_empty() {
            return;
        }
        let current = self.pos.map(|p| self.order[p]);
        let mut rest: Vec<usize> = (0..self.tracks.len())
            .filter(|&i| Some(i) != current)
            .collect();
        rng.shuffle(&mut rest);
        self.order.clear();
        self.order.extend(current);
        self.order.extend(rest);
        if current.is_some() {
            self.pos = Some(0);
        }
    }

    /// Вернуть исходный порядок, не прерывая текущий трек.
    pub fn unshuffle(&mut self) {
        let current = self.pos.map(|p| self.order[p]);
        self.order.clear();
        self.order.extend(0..self.tracks.len());
        self.pos = current;
    }

    pub fn source(&self) -> Option<&Source> {
        self.source.as_ref()
    }

    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    /// Место текущего трека в порядке игры.
    pub fn pos(&self) -> Option<usize> {
        self.pos
    }

    pub fn set_pos(&mut self, pos: usize) {
        if pos < self.order.len() {
            self.pos = Some(pos);
        }
    }

    pub fn current(&self) -> Option<&Track> {
        self.pos.and_then(|p| self.at(p))
    }

    /// Трек на этом месте порядка игры.
    pub fn at(&self, pos: usize) -> Option<&Track> {
        self.order.get(pos).map(|&i| &self.tracks[i])
    }

    /// Есть ли что играть после текущего.
    pub fn has_next(&self) -> bool {
        self.pos.is_some_and(|p| p + 1 < self.order.len())
    }

    /// Последний ли сейчас трек в порядке игры.
    pub fn at_end(&self) -> bool {
        self.pos.is_some_and(|p| p + 1 == self.order.len())
    }

    /// Сколько треков осталось после текущего.
    pub fn left(&self) -> usize {
        self.pos.map_or(0, |p| self.order.len() - p - 1)
    }

    /// `full_id` последних `n` треков очереди: волне — чтобы сервер не повторялся.
    pub fn recent_ids(&self, n: usize) -> Vec<String> {
        self.tracks[self.tracks.len().saturating_sub(n)..]
            .iter()
            .map(Track::full_id)
            .collect()
    }

    /// Треки в порядке игры.
    pub fn in_order(&self) -> impl Iterator<Item = &Track> {
        self.order.iter().map(|&i| &self.tracks[i])
    }
}

/// Маленький генератор случайных чисел (xorshift64*) для перемешивания: качества
/// хватает, а зависимость ради этого не нужна. Зерно в тестах — постоянное.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        // Из нуля xorshift не выходит.
        Self(seed.max(1))
    }

    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Число от 0 до `n` (не включая).
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    /// Перемешать по Фишеру — Йейтсу.
    pub fn shuffle<T>(&mut self, items: &mut [T]) {
        for i in (1..items.len()).rev() {
            items.swap(i, self.below(i + 1));
        }
    }
}

/// Случайное зерно: ключи RandomState берутся у системы.
pub fn seed() -> u64 {
    let mut h = RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
    );
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: &str) -> Track {
        Track {
            id: id.into(),
            album_id: Some(format!("a{id}")),
            title: format!("Трек {id}"),
            version: None,
            artists: vec!["Исполнитель".into()],
            cover_uri: None,
            duration_ms: 200_000,
            available: true,
        }
    }

    fn ids(q: &Queue) -> Vec<String> {
        q.in_order().map(|t| t.id.clone()).collect()
    }

    fn search(n: usize) -> Vec<Track> {
        (0..n).map(|i| track(&i.to_string())).collect()
    }

    #[test]
    fn shuffle_keeps_the_current_track_and_permutes_the_rest() {
        let mut q = Queue::default();
        let mut rng = Rng::new(7);
        q.replace(
            search(10),
            Source::Search { query: "x".into() },
            3,
            false,
            &mut rng,
        );
        q.shuffle(&mut rng);
        assert_eq!(q.current().unwrap().id, "3");
        assert_eq!(q.pos(), Some(0));
        let in_order: Vec<String> = (0..10).map(|i| i.to_string()).collect();
        let mut got = ids(&q);
        assert_ne!(got, in_order);
        got.sort_by_key(|id| id.parse::<usize>().unwrap());
        assert_eq!(got, in_order, "те же треки, только в другом порядке");
    }

    #[test]
    fn unshuffle_returns_the_order_and_stays_on_the_track() {
        let mut q = Queue::default();
        let mut rng = Rng::new(7);
        q.replace(
            search(10),
            Source::Search { query: "x".into() },
            0,
            true,
            &mut rng,
        );
        q.set_pos(4);
        let playing = q.current().unwrap().id.clone();
        q.unshuffle();
        assert_eq!(q.current().unwrap().id, playing);
        assert_eq!(q.pos(), Some(playing.parse().unwrap()));
        assert_eq!(ids(&q), (0..10).map(|i| i.to_string()).collect::<Vec<_>>());
    }

    #[test]
    fn replace_with_shuffle_starts_with_the_chosen_track() {
        let mut q = Queue::default();
        q.replace(
            search(8),
            Source::Search { query: "x".into() },
            5,
            true,
            &mut Rng::new(1),
        );
        assert_eq!(q.current().unwrap().id, "5");
        assert_eq!(q.pos(), Some(0));
        assert_eq!(q.left(), 7);
    }

    #[test]
    fn the_wave_is_never_shuffled_and_grows_in_order() {
        let mut q = Queue::default();
        let mut rng = Rng::new(3);
        q.replace(search(3), Source::Wave, 0, true, &mut rng);
        q.shuffle(&mut rng);
        assert_eq!(ids(&q), ["0", "1", "2"]);
        q.extend(vec![track("3"), track("4")]);
        assert_eq!(ids(&q), ["0", "1", "2", "3", "4"]);
        assert_eq!(q.recent_ids(2), ["3:a3", "4:a4"]);
    }

    #[test]
    fn the_same_seed_gives_the_same_order() {
        let order = |seed| {
            let mut q = Queue::default();
            q.replace(
                search(12),
                Source::Search { query: "x".into() },
                0,
                true,
                &mut Rng::new(seed),
            );
            ids(&q)
        };
        assert_eq!(order(42), order(42));
        assert_ne!(order(42), order(43));
    }

    #[test]
    fn end_and_next_follow_the_play_order() {
        let mut q = Queue::default();
        q.replace(
            search(2),
            Source::Search { query: "x".into() },
            0,
            false,
            &mut Rng::new(1),
        );
        assert!(q.has_next());
        assert!(!q.at_end());
        q.set_pos(1);
        assert!(!q.has_next());
        assert!(q.at_end());
        q.set_pos(5);
        assert_eq!(q.pos(), Some(1), "за край не уходим");
    }
}
