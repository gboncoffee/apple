//! What plays next: the list of songs played (a song, the songs selected,
//! an artist, an album, a playlist), in shuffled order when shuffling;
//! songs the user put "up next" come before the rest of it.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::library::Track;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

impl Repeat {
    /// The mode after this one, as the repeat button goes round.
    pub fn next(self) -> Repeat {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Queue {
    /// The list playing, as it was when a song of it was played.
    list: Vec<Track>,
    /// The order its songs play in: indices of `list`.
    order: Vec<usize>,
    /// Where in `order` the list is (the song playing, unless an up-next one is).
    pos: Option<usize>,
    /// Songs to play before the rest of the list, first first.
    pub up_next: VecDeque<Track>,
    /// The song playing (or paused), if any.
    current: Option<Track>,
    shuffle: bool,
    pub repeat: Repeat,
    seed: u64,
}

impl Queue {
    pub fn new(shuffle: bool, repeat: Repeat) -> Queue {
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0x9e37_79b9, |d| d.as_nanos() as u64) | 1;
        Queue { shuffle, repeat, seed, ..Queue::default() }
    }

    pub fn current(&self) -> Option<&Track> {
        self.current.as_ref()
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    /// A random number below `n` (xorshift: shuffling needs no better).
    fn below(&mut self, n: usize) -> usize {
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.seed = x;
        (x % n.max(1) as u64) as usize
    }

    /// `order` shuffled, `first` (an index of `list`) put first.
    fn reshuffle(&mut self, first: Option<usize>) {
        let mut order: Vec<usize> = (0..self.list.len()).collect();
        for i in (1..order.len()).rev() {
            let j = self.below(i + 1);
            order.swap(i, j);
        }
        if let Some(f) = first
            && let Some(at) = order.iter().position(|&i| i == f)
        {
            order.swap(0, at);
        }
        self.order = order;
    }

    /// Plays `list` from its song `index`: the song to play.
    pub fn start(&mut self, list: Vec<Track>, index: usize) -> Option<Track> {
        self.list = list;
        if self.list.is_empty() {
            self.order.clear();
            self.pos = None;
            self.current = None;
            return None;
        }
        let index = index.min(self.list.len() - 1);
        if self.shuffle {
            self.reshuffle(Some(index));
            self.pos = Some(0);
        } else {
            self.order = (0..self.list.len()).collect();
            self.pos = Some(index);
        }
        self.current = Some(self.list[index].clone());
        self.current.clone()
    }

    /// Shuffles (or stops shuffling) the rest of the list.
    pub fn set_shuffle(&mut self, shuffle: bool) {
        if shuffle == self.shuffle {
            return;
        }
        self.shuffle = shuffle;
        let at = self.pos.map(|p| self.order[p]);
        if shuffle {
            self.reshuffle(at);
            self.pos = at.map(|_| 0);
        } else {
            self.order = (0..self.list.len()).collect();
            self.pos = at;
        }
    }

    /// The song that would play after this one ends (or is skipped, when
    /// `skipped`), without moving to it.
    pub fn peek(&self, skipped: bool) -> Option<Track> {
        if !skipped && self.repeat == Repeat::One && self.current.is_some() {
            return self.current.clone();
        }
        if let Some(t) = self.up_next.front() {
            return Some(t.clone());
        }
        let next = self.pos.map_or(0, |p| p + 1);
        if next < self.order.len() {
            return Some(self.list[self.order[next]].clone());
        }
        if self.repeat != Repeat::Off && !self.order.is_empty() {
            return Some(self.list[self.order[0]].clone());
        }
        None
    }

    /// Moves to the song after this one: the one [`Queue::peek`] answers.
    pub fn advance(&mut self, skipped: bool) -> Option<Track> {
        if !skipped && self.repeat == Repeat::One && self.current.is_some() {
            return self.current.clone();
        }
        if let Some(t) = self.up_next.pop_front() {
            self.current = Some(t);
            return self.current.clone();
        }
        let next = self.pos.map_or(0, |p| p + 1);
        let next = if next < self.order.len() {
            Some(next)
        } else if self.repeat != Repeat::Off && !self.order.is_empty() {
            if self.shuffle {
                self.reshuffle(None);
            }
            Some(0)
        } else {
            None
        };
        self.pos = next;
        self.current = next.map(|p| self.list[self.order[p]].clone());
        self.current.clone()
    }

    /// Moves to the song before this one in the list (the first stays).
    pub fn back(&mut self) -> Option<Track> {
        let prev = match self.pos {
            Some(0) if self.repeat == Repeat::All && !self.order.is_empty() => self.order.len() - 1,
            Some(0) | None => 0,
            Some(p) => p - 1,
        };
        if self.order.is_empty() {
            return self.current.clone();
        }
        self.pos = Some(prev);
        self.current = Some(self.list[self.order[prev]].clone());
        self.current.clone()
    }

    /// Plays nothing: the list is kept (playing again starts it over).
    pub fn stop(&mut self) {
        self.current = None;
    }

    /// The songs to play after this one, in their order (up to `max`).
    pub fn upcoming(&self, max: usize) -> Vec<Track> {
        let mut out: Vec<Track> = self.up_next.iter().take(max).cloned().collect();
        let from = self.pos.map_or(0, |p| p + 1);
        out.extend(self.order.iter().skip(from).take(max.saturating_sub(out.len())).map(|&i| self.list[i].clone()));
        out
    }

    /// How many songs [`Queue::upcoming`] has.
    pub fn upcoming_len(&self) -> usize {
        self.up_next.len() + self.order.len().saturating_sub(self.pos.map_or(0, |p| p + 1))
    }

    /// The `n`th song of [`Queue::upcoming`].
    pub fn upcoming_get(&self, n: usize) -> Option<&Track> {
        if n < self.up_next.len() {
            return self.up_next.get(n);
        }
        let at = self.pos.map_or(0, |p| p + 1) + n - self.up_next.len();
        self.order.get(at).map(|&i| &self.list[i])
    }

    /// Plays nothing after this song.
    pub fn clear_upcoming(&mut self) {
        self.up_next.clear();
        self.order.truncate(self.pos.map_or(0, |p| p + 1));
    }

    /// Jumps to the `n`th song of [`Queue::upcoming`], dropping those before it.
    pub fn jump(&mut self, n: usize) -> Option<Track> {
        let mut n = n;
        while n > 0 && !self.up_next.is_empty() {
            self.up_next.pop_front();
            n -= 1;
        }
        if n == 0 && !self.up_next.is_empty() {
            return self.advance(true);
        }
        let from = self.pos.map_or(0, |p| p + 1);
        if from + n < self.order.len() {
            self.pos = Some(from + n);
            self.current = Some(self.list[self.order[from + n]].clone());
        }
        self.current.clone()
    }

    /// Takes the `n`th song out of [`Queue::upcoming`].
    pub fn remove_upcoming(&mut self, n: usize) {
        if n < self.up_next.len() {
            self.up_next.remove(n);
            return;
        }
        let at = self.pos.map_or(0, |p| p + 1) + n - self.up_next.len();
        // The list keeps the song; the order just no longer visits it.
        if at < self.order.len() {
            self.order.remove(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn track(name: &str) -> Track {
        Track {
            path: PathBuf::from(format!("/m/{name}.mp3")),
            title: name.into(),
            artist: "A".into(),
            album_artist: String::new(),
            album: "B".into(),
            genre: String::new(),
            year: None,
            track_no: None,
            disc_no: None,
            duration: 100.0,
            size: 1,
            mtime: 0,
            added: 0,
        }
    }

    fn list(names: &[&str]) -> Vec<Track> {
        names.iter().map(|n| track(n)).collect()
    }

    fn title(t: Option<Track>) -> Option<String> {
        t.map(|t| t.title)
    }

    #[test]
    fn a_list_plays_on_from_the_song_chosen_and_ends() {
        let mut q = Queue::new(false, Repeat::Off);
        assert_eq!(title(q.start(list(&["a", "b", "c"]), 1)), Some("b".into()));
        assert_eq!(title(q.peek(false)), Some("c".into()));
        assert_eq!(title(q.advance(false)), Some("c".into()));
        assert_eq!(q.peek(false), None);
        assert_eq!(q.advance(false), None);
    }

    #[test]
    fn repeat_all_goes_round_and_repeat_one_stays_unless_skipped() {
        let mut q = Queue::new(false, Repeat::All);
        q.start(list(&["a", "b"]), 1);
        assert_eq!(title(q.advance(false)), Some("a".into()));
        q.repeat = Repeat::One;
        assert_eq!(title(q.advance(false)), Some("a".into()));
        assert_eq!(title(q.advance(true)), Some("b".into()));
    }

    #[test]
    fn up_next_comes_first_and_back_goes_back_in_the_list() {
        let mut q = Queue::new(false, Repeat::Off);
        q.start(list(&["a", "b", "c"]), 0);
        q.up_next.push_back(track("x"));
        assert_eq!(q.upcoming(10).iter().map(|t| t.title.as_str()).collect::<Vec<_>>(), ["x", "b", "c"]);
        assert_eq!(title(q.advance(false)), Some("x".into()));
        assert_eq!(title(q.advance(false)), Some("b".into()));
        assert_eq!(title(q.back()), Some("a".into()));
        assert_eq!(title(q.back()), Some("a".into()));
    }

    #[test]
    fn shuffling_plays_every_song_once_starting_with_the_chosen_one() {
        let names: Vec<String> = (0..50).map(|i| i.to_string()).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut q = Queue::new(true, Repeat::Off);
        assert_eq!(title(q.start(list(&names), 7)), Some("7".into()));
        let mut seen = vec!["7".to_string()];
        while let Some(t) = q.advance(false) {
            seen.push(t.title);
        }
        assert_eq!(seen.len(), 50);
        let in_order: Vec<String> = (0..50).map(|i| i.to_string()).collect();
        assert_ne!(seen, in_order);
        seen.sort_by_key(|s| s.parse::<u32>().unwrap());
        assert_eq!(seen, in_order);
    }

    #[test]
    fn upcoming_songs_are_counted_got_and_cleared() {
        let mut q = Queue::new(false, Repeat::Off);
        q.start(list(&["a", "b", "c"]), 0);
        q.up_next.push_back(track("x"));
        assert_eq!(q.upcoming_len(), 3);
        let got: Vec<&str> = (0..3).map(|i| q.upcoming_get(i).unwrap().title.as_str()).collect();
        assert_eq!(got, ["x", "b", "c"]);
        assert!(q.upcoming_get(3).is_none());
        q.clear_upcoming();
        assert_eq!(q.upcoming_len(), 0);
        assert_eq!(title(q.current().cloned()), Some("a".into()));
        assert_eq!(q.advance(false), None);
    }

    #[test]
    fn jumping_drops_the_songs_before() {
        let mut q = Queue::new(false, Repeat::Off);
        q.start(list(&["a", "b", "c", "d"]), 0);
        q.up_next.push_back(track("x"));
        assert_eq!(title(q.jump(2)), Some("c".into()));
        assert!(q.up_next.is_empty());
        assert_eq!(title(q.advance(false)), Some("d".into()));
    }
}
