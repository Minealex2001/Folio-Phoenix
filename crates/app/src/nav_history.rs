//! Back and forward through what was shown, like a browser: pages and screens in the order they were
//! visited. Pure data (no GPUI) so the rules are unit-tested; the app records and replays it in
//! `app.rs` (`nav_record`, `nav_step`).

use crate::screens::MainView;

/// The most places remembered; the oldest go first.
pub const LIMIT: usize = 100;

/// A place to go back to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Page(String),
    /// A page reached through a link to one of its blocks (page, block): coming back lands on the block again.
    Block(String, String),
    /// A screen of the main area (never `Page` or `Preview`).
    Screen(MainView),
}

#[derive(Default, Debug)]
pub struct NavHistory {
    places: Vec<Place>,
    /// Index of the place shown (meaningless while `places` is empty).
    at: usize,
}

impl NavHistory {
    /// A place was shown. The same place twice in a row counts once; a visit after going back drops
    /// what was ahead.
    pub fn visit(&mut self, place: Place) {
        if self.places.get(self.at) == Some(&place) {
            return;
        }
        if !self.places.is_empty() {
            self.places.truncate(self.at + 1);
        }
        self.places.push(place);
        if self.places.len() > LIMIT {
            self.places.remove(0);
        }
        self.at = self.places.len() - 1;
    }

    pub fn can_back(&self) -> bool {
        !self.places.is_empty() && self.at > 0
    }

    pub fn can_forward(&self) -> bool {
        self.at + 1 < self.places.len()
    }

    /// Move one place back (`-1`) or forward (`1`) and return it.
    pub fn step(&mut self, delta: isize) -> Option<&Place> {
        let to = self.at.checked_add_signed(delta).filter(|&i| i < self.places.len())?;
        self.at = to;
        self.places.get(to)
    }

    /// Forget the pages `keep` says no longer exist (trashed, deleted, another notebook). Neighbours that
    /// become equal merge into one.
    pub fn retain_pages(&mut self, keep: impl Fn(&str) -> bool) {
        let mut out: Vec<Place> = Vec::with_capacity(self.places.len());
        let mut at = 0;
        for (i, p) in self.places.drain(..).enumerate() {
            let gone = matches!(&p, Place::Page(id) | Place::Block(id, _) if !keep(id));
            if !gone && out.last() != Some(&p) {
                out.push(p);
            }
            if i <= self.at {
                at = out.len().saturating_sub(1);
            }
        }
        self.places = out;
        self.at = at;
    }

    pub fn clear(&mut self) {
        self.places.clear();
        self.at = 0;
    }

    /// The last place that counts: what is under a screen that is not one (a meeting, a preview).
    pub fn current(&self) -> Option<&Place> {
        self.places.get(self.at)
    }
}

/// The keys of back and forward: Cmd+[ and Cmd+] on macOS (there Alt+arrows move by words), Alt+arrows
/// elsewhere.
pub fn keys(mac: bool) -> (&'static str, &'static str) {
    if mac { ("cmd-[", "cmd-]") } else { ("alt-left", "alt-right") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(id: &str) -> Place {
        Place::Page(id.into())
    }

    #[test]
    fn back_and_forward_walk_the_visits() {
        let mut h = NavHistory::default();
        assert!(!h.can_back() && !h.can_forward());
        h.visit(page("a"));
        h.visit(Place::Screen(MainView::Home));
        h.visit(page("b"));
        assert!(h.can_back() && !h.can_forward());
        assert_eq!(h.step(-1), Some(&Place::Screen(MainView::Home)));
        assert_eq!(h.step(-1), Some(&page("a")));
        assert_eq!(h.step(-1), None);
        assert_eq!(h.current(), Some(&page("a")));
        assert_eq!(h.step(1), Some(&Place::Screen(MainView::Home)));
        // Arriving where we went back to records nothing.
        h.visit(Place::Screen(MainView::Home));
        assert!(h.can_forward());
        // A new visit drops what was ahead.
        h.visit(page("c"));
        assert!(!h.can_forward());
        assert_eq!(h.step(-1), Some(&Place::Screen(MainView::Home)));
    }

    #[test]
    fn repeats_count_once_and_the_oldest_go_past_the_limit() {
        let mut h = NavHistory::default();
        h.visit(page("a"));
        h.visit(page("a"));
        assert!(!h.can_back());
        for i in 0..LIMIT + 20 {
            h.visit(page(&i.to_string()));
        }
        assert_eq!(h.places.len(), LIMIT);
        assert_eq!(h.places[0], page("20"));
        assert_eq!(h.current(), Some(&page(&(LIMIT + 19).to_string())));
    }

    #[test]
    fn trashed_pages_leave_and_neighbours_merge() {
        let mut h = NavHistory::default();
        for p in [page("a"), page("x"), page("a"), page("b"), page("x"), page("c")] {
            h.visit(p);
        }
        h.step(-1); // at x (index 4)
        h.step(-1); // at b
        h.retain_pages(|id| id != "x");
        assert_eq!(h.places, vec![page("a"), page("b"), page("c")]);
        assert_eq!(h.current(), Some(&page("b")));
        // The shown page itself goes: the place before it is current.
        h.retain_pages(|id| id != "b");
        assert_eq!(h.current(), Some(&page("a")));
        assert!(h.can_forward());
        h.retain_pages(|_| false);
        assert!(!h.can_back() && !h.can_forward());
        h.visit(page("z"));
        assert_eq!(h.current(), Some(&page("z")));
    }

    #[test]
    fn clear_forgets_everything() {
        let mut h = NavHistory::default();
        h.visit(page("a"));
        h.visit(page("b"));
        h.clear();
        assert!(!h.can_back() && !h.can_forward());
    }

    #[test]
    fn keys_follow_the_system() {
        assert_eq!(keys(true), ("cmd-[", "cmd-]"));
        assert_eq!(keys(false), ("alt-left", "alt-right"));
        // The editor moves by words with Alt+arrows on macOS only: the keys never collide there.
        assert!(!keys(true).0.starts_with("alt"));
        // GPUI reads all of them (and F11, modo zen's key).
        for k in [keys(true).0, keys(true).1, keys(false).0, keys(false).1, "f11"] {
            assert!(gpui::Keystroke::parse(k).is_ok(), "{k}");
        }
    }
    #[test]
    fn a_block_is_a_place_of_its_own_and_goes_with_its_page() {
        let mut h = NavHistory::default();
        h.visit(page("a"));
        h.visit(Place::Block("b".into(), "x".into()));
        h.visit(page("c"));
        assert_eq!(h.step(-1), Some(&Place::Block("b".into(), "x".into())));
        h.retain_pages(|id| id != "b");
        assert_eq!(h.places, vec![page("a"), page("c")]);
    }
}
