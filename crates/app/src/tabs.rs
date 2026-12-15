//! The open tabs: which pages are open, which one is shown, and where each was
//! scrolled to. Pure data (no GPUI) so the rules are unit-tested.

/// One tab: a page and what to restore when it comes back.
#[derive(Clone, Debug, PartialEq)]
pub struct TabState {
    /// Stays the same while the tab shows one page after another (the strip animates tabs, not pages).
    pub uid: u64,
    pub page_id: String,
    pub title: String,
    /// Row and pixel offset the page was scrolled to when the tab was left.
    pub scroll: Option<(usize, f32)>,
}

/// What closing a tab did to the shown page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    /// The shown tab did not change.
    Same,
    /// The shown tab was closed: this tab (an index after the removal) must be loaded.
    Switch(usize),
    /// No tab is left.
    Empty,
}

#[derive(Default, Debug)]
pub struct Tabs {
    tabs: Vec<TabState>,
    active: Option<usize>,
    next_uid: u64,
}

impl Tabs {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &TabState> {
        self.tabs.iter()
    }

    pub fn get(&self, ix: usize) -> Option<&TabState> {
        self.tabs.get(ix)
    }

    pub fn active_index(&self) -> Option<usize> {
        self.active
    }

    pub fn active(&self) -> Option<&TabState> {
        self.active.and_then(|i| self.tabs.get(i))
    }

    pub fn find(&self, page_id: &str) -> Option<usize> {
        self.tabs.iter().position(|t| t.page_id == page_id)
    }

    fn fresh(uid: u64, page_id: &str, title: &str) -> TabState {
        TabState { uid, page_id: page_id.to_string(), title: title.to_string(), scroll: None }
    }

    /// Remember where the shown tab is scrolled to.
    pub fn save_scroll(&mut self, scroll: Option<(usize, f32)>) {
        if let Some(i) = self.active {
            self.tabs[i].scroll = scroll;
        }
    }

    /// Show `page_id` in the current tab (a page that is already open elsewhere
    /// just gets its tab shown). With no tab open, one is created. Returns the
    /// shown tab's index.
    pub fn open_current(&mut self, page_id: &str, title: &str) -> usize {
        if let Some(i) = self.find(page_id) {
            self.active = Some(i);
            return i;
        }
        match self.active {
            Some(a) => {
                self.tabs[a] = Self::fresh(self.tabs[a].uid, page_id, title);
                a
            }
            None => self.open_new(page_id, title),
        }
    }

    /// Show `page_id` in a new tab at the end (or its existing tab).
    pub fn open_new(&mut self, page_id: &str, title: &str) -> usize {
        if let Some(i) = self.find(page_id) {
            self.active = Some(i);
            return i;
        }
        self.next_uid += 1;
        self.tabs.push(Self::fresh(self.next_uid, page_id, title));
        let i = self.tabs.len() - 1;
        self.active = Some(i);
        i
    }

    /// Show tab `ix`.
    pub fn activate(&mut self, ix: usize) -> bool {
        if ix < self.tabs.len() {
            self.active = Some(ix);
            true
        } else {
            false
        }
    }

    pub fn close(&mut self, ix: usize) -> Closed {
        if ix >= self.tabs.len() {
            return Closed::Same;
        }
        self.tabs.remove(ix);
        if self.tabs.is_empty() {
            self.active = None;
            return Closed::Empty;
        }
        match self.active {
            Some(a) if a == ix => {
                let next = ix.min(self.tabs.len() - 1);
                self.active = Some(next);
                Closed::Switch(next)
            }
            Some(a) if a > ix => {
                self.active = Some(a - 1);
                Closed::Same
            }
            _ => Closed::Same,
        }
    }

    /// The tab `delta` steps from the shown one, wrapping around.
    pub fn cycle(&self, delta: isize) -> Option<usize> {
        let a = self.active?;
        let n = self.tabs.len() as isize;
        if n < 2 {
            return None;
        }
        Some((a as isize + delta).rem_euclid(n) as usize)
    }

    pub fn rename(&mut self, page_id: &str, title: &str) {
        for t in self.tabs.iter_mut().filter(|t| t.page_id == page_id) {
            t.title = title.to_string();
        }
    }

    /// Drop the tabs of trashed pages. Returns what happened to the shown tab.
    pub fn remove_pages(&mut self, ids: &[String]) -> Closed {
        let mut result = Closed::Same;
        let mut ix = 0;
        while ix < self.tabs.len() {
            if ids.contains(&self.tabs[ix].page_id) {
                match self.close(ix) {
                    Closed::Same => {}
                    other => result = other,
                }
            } else {
                ix += 1;
            }
        }
        // `close` may have chosen a tab that is also about to go; the loop above has
        // removed all of them by now, so the answer is whatever the shown tab is.
        if let Closed::Switch(_) = result {
            if let Some(a) = self.active {
                result = Closed::Switch(a);
            }
        }
        result
    }

    pub fn clear(&mut self) {
        self.tabs.clear();
        self.active = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(t: &Tabs) -> Vec<&str> {
        t.iter().map(|x| x.page_id.as_str()).collect()
    }

    #[test]
    fn open_current_replaces_the_shown_tab_and_reuses_open_pages() {
        let mut t = Tabs::new();
        assert_eq!(t.open_current("a", "A"), 0);
        t.open_new("b", "B");
        assert_eq!(t.active_index(), Some(1));
        // current tab is b: opening c replaces it
        assert_eq!(t.open_current("c", "C"), 1);
        assert_eq!(ids(&t), ["a", "c"]);
        // a page that is open elsewhere is shown, nothing is replaced
        assert_eq!(t.open_current("a", "A"), 0);
        assert_eq!(ids(&t), ["a", "c"]);
        assert_eq!(t.active_index(), Some(0));
    }

    #[test]
    fn open_new_appends_once() {
        let mut t = Tabs::new();
        t.open_new("a", "A");
        t.open_new("b", "B");
        assert_eq!(t.open_new("a", "A"), 0);
        assert_eq!(t.len(), 2);
        assert_eq!(t.active_index(), Some(0));
    }

    #[test]
    fn closing_picks_the_neighbour_and_keeps_the_shown_tab() {
        let mut t = Tabs::new();
        for (i, n) in ["a", "b", "c", "d"].iter().enumerate() {
            t.open_new(n, n);
            assert_eq!(t.active_index(), Some(i));
        }
        t.activate(2);
        // closing a tab before the shown one keeps showing it
        assert_eq!(t.close(0), Closed::Same);
        assert_eq!(t.active().unwrap().page_id, "c");
        // closing the shown one shows the tab that took its place
        assert_eq!(t.close(1), Closed::Switch(1));
        assert_eq!(t.active().unwrap().page_id, "d");
        // closing the last position shows the new last
        assert_eq!(t.close(1), Closed::Switch(0));
        assert_eq!(t.active().unwrap().page_id, "b");
        assert_eq!(t.close(0), Closed::Empty);
        assert!(t.is_empty() && t.active().is_none());
        assert_eq!(t.close(3), Closed::Same);
    }

    #[test]
    fn cycling_wraps_both_ways_and_needs_two_tabs() {
        let mut t = Tabs::new();
        assert_eq!(t.cycle(1), None);
        t.open_new("a", "A");
        assert_eq!(t.cycle(1), None);
        t.open_new("b", "B");
        t.open_new("c", "C");
        t.activate(2);
        assert_eq!(t.cycle(1), Some(0));
        assert_eq!(t.cycle(-1), Some(1));
        t.activate(0);
        assert_eq!(t.cycle(-1), Some(2));
    }

    #[test]
    fn scroll_is_remembered_per_tab_and_reset_when_the_page_changes() {
        let mut t = Tabs::new();
        t.open_new("a", "A");
        t.save_scroll(Some((40, 3.5)));
        t.open_new("b", "B");
        assert_eq!(t.active().unwrap().scroll, None);
        t.open_current("a", "A");
        assert_eq!(t.active().unwrap().scroll, Some((40, 3.5)));
        t.open_current("z", "Z");
        assert_eq!(t.active().unwrap().scroll, None);
    }

    #[test]
    fn rename_and_remove_pages() {
        let mut t = Tabs::new();
        for n in ["a", "b", "c"] {
            t.open_new(n, n);
        }
        t.rename("b", "Beta");
        assert_eq!(t.get(1).unwrap().title, "Beta");
        t.activate(1);
        // b and c go away while b is shown: the survivor is shown
        let r = t.remove_pages(&["b".to_string(), "c".to_string()]);
        assert_eq!(r, Closed::Switch(0));
        assert_eq!(ids(&t), ["a"]);
        let r = t.remove_pages(&["a".to_string()]);
        assert_eq!(r, Closed::Empty);
        let mut t = Tabs::new();
        t.open_new("a", "a");
        t.open_new("b", "b");
        assert_eq!(t.remove_pages(&["a".to_string()]), Closed::Same);
        assert_eq!(t.active().unwrap().page_id, "b");
    }
}
