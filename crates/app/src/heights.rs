//! Row-height model behind the page scrollbar.
//!
//! GPUI's `list` only knows the heights of rows it has laid out, drops all of
//! them whenever its width changes, and offers no per-row estimate API, so its
//! own totals make a poor scrollbar. This model keeps one height per row
//! (header, blocks, footer): a text-length based estimate until the row has
//! been laid out at the current width, the measured height afterwards.
//!
//! Estimates wrap text with an average character width that is calibrated
//! from the rows that were measured, so they converge quickly. The thumb is
//! computed from this model only (`total`, `offset_of`), and dragging maps
//! the thumb back to a row with `row_at`, so what the user sees and what a
//! drag does always agree, whatever the list thinks.
//!
//! No GPUI types: everything is plain `f32` pixels and unit-testable.

use std::collections::HashMap;

/// Layout constants of the page (see `Theme` and `blocks.rs`), in pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Metrics {
    pub body_size: f32,
    pub body_line_height: f32,
    pub small_size: f32,
    pub code_size: f32,
    pub title_size: f32,
    pub heading_sizes: [f32; 3],
    pub heading_line_height: f32,
    pub indent_per_depth: f32,
    pub block_gap: f32,
    pub content_max_width: f32,
    pub content_pad_x: f32,
    /// Line height in pixels of the page title.
    pub title_line_height: f32,
    /// Space above each heading level.
    pub heading_top: [f32; 3],
    /// Fixed part of the header (breadcrumb, paddings, gaps), without title lines.
    pub header_fixed: f32,
    /// Extra header height when the page has an emoji.
    pub header_emoji: f32,
    /// Space left of a to-do's text (checkbox and gap).
    pub todo_lead: f32,
}

/// What a row is, as far as its height goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    /// Page header: breadcrumb, title (and emoji); `extra` is the estimated height of the rest
    /// (actions row, cover, description, properties line: see `page_header::header_extra_height`).
    Header { emoji: bool, extra: f32 },
    Footer,
    /// Text that wraps: `lead` is space taken left of the text (markers,
    /// borders, padding), `chrome` fixed height around it, `font` the size
    /// used to guess the wrapping and `line` the line height.
    Text { lead: f32, chrome: f32, font: f32, line: f32 },
    /// Preformatted: no wrapping guess, `chrome` + one `line` per `\n`.
    Code { chrome: f32, line: f32 },
    /// Fixed height.
    Fixed(f32),
    /// Table: `chrome` fixed height around the grid, `row_h` per row; the row count
    /// travels in `RowInfo::chars` (see `table::quick_row_count`). Wrapped cells make
    /// rows taller than this, which the measured height then corrects.
    Table { chrome: f32, row_h: f32 },
    /// Picture: `chrome` around it, natural size once known (else 16:9), `factor`
    /// the stored width share (see `image::display_size`).
    Image { chrome: f32, natural: Option<(u32, u32)>, factor: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RowInfo {
    pub uid: u64,
    pub shape: Shape,
    pub depth: u32,
    /// Bytes of source text.
    pub chars: u32,
    pub newlines: u32,
}

pub const HEADER_UID: u64 = u64::MAX;
pub const FOOTER_UID: u64 = u64::MAX - 1;

/// Average glyph width as a fraction of the font size, before calibration.
const AVG_CHAR_EM: f32 = 0.5;

pub struct HeightModel {
    m: Metrics,
    /// Width of the list (not of the text column) the heights are for.
    width: f32,
    rows: Vec<RowInfo>,
    h: Vec<f32>,
    total: f32,
    /// uid -> (list width, height) of rows laid out by the list.
    measured: HashMap<u64, (f32, f32)>,
    /// Calibration of the wrapping guess: measured lines / guessed lines.
    k: f32,
    k_applied: f32,
    sum_measured_lines: f32,
    sum_guessed_lines: f32,
}

impl HeightModel {
    pub fn new(m: Metrics) -> Self {
        HeightModel {
            m,
            width: 0.,
            rows: Vec::new(),
            h: Vec::new(),
            total: 0.,
            measured: HashMap::new(),
            k: 1.,
            k_applied: 1.,
            sum_measured_lines: 0.,
            sum_guessed_lines: 0.,
        }
    }

    /// The layout constants in use.
    pub fn metrics(&self) -> &Metrics {
        &self.m
    }

    /// New layout constants (a different theme): measured heights no longer apply.
    pub fn set_metrics(&mut self, m: Metrics) {
        self.m = m;
        self.measured.clear();
        self.rebuild();
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn total(&self) -> f32 {
        self.total
    }

    pub fn height(&self, row: usize) -> f32 {
        self.h.get(row).copied().unwrap_or(0.)
    }

    pub fn is_measured(&self, row: usize) -> bool {
        self.rows
            .get(row)
            .is_some_and(|r| self.measured.get(&r.uid).is_some_and(|&(w, _)| same_width(w, self.width)))
    }

    /// Mean row height, for the list's uniform hint of unmeasured rows.
    pub fn average(&self) -> f32 {
        if self.h.is_empty() { 34. } else { self.total / self.h.len() as f32 }
    }

    /// Forget everything about the rows (a new page).
    pub fn clear(&mut self) {
        self.rows.clear();
        self.h.clear();
        self.total = 0.;
        self.measured.clear();
        self.k = 1.;
        self.k_applied = 1.;
        self.sum_measured_lines = 0.;
        self.sum_guessed_lines = 0.;
    }

    /// Replace the rows (header first, footer last). Heights already measured
    /// for a uid at the current width are kept.
    pub fn set_rows(&mut self, rows: Vec<RowInfo>) {
        self.rows = rows;
        self.rebuild();
    }

    /// The list got a new width: measured heights of other widths are stale.
    /// Returns whether anything changed.
    pub fn set_width(&mut self, width: f32) -> bool {
        if same_width(self.width, width) {
            return false;
        }
        self.width = width;
        self.rebuild();
        true
    }

    /// A row's text changed (typing): re-guess it until the list measures it.
    pub fn update_text(&mut self, row: usize, chars: u32, newlines: u32) {
        let Some(info) = self.rows.get_mut(row) else { return };
        info.chars = chars;
        info.newlines = newlines;
        let info = *info;
        // A measured height of the old text is no better than a guess now.
        self.measured.remove(&info.uid);
        let est = self.estimate(&info);
        self.set_height(row, est);
    }

    /// The list laid `row` out at the current width and found it `height` tall.
    pub fn record(&mut self, row: usize, height: f32) {
        let Some(info) = self.rows.get(row).copied() else { return };
        if self.h[row] == height && self.is_measured(row) {
            return;
        }
        self.measured.insert(info.uid, (self.width, height));
        self.set_height(row, height);
        self.calibrate(&info, height);
    }

    fn set_height(&mut self, row: usize, h: f32) {
        self.total += h - self.h[row];
        self.h[row] = h;
    }

    fn rebuild(&mut self) {
        self.h = (0..self.rows.len()).map(|i| self.height_for(i)).collect();
        self.total = self.h.iter().sum();
        self.k_applied = self.k;
    }

    fn height_for(&self, row: usize) -> f32 {
        let info = &self.rows[row];
        match self.measured.get(&info.uid) {
            Some(&(w, h)) if same_width(w, self.width) => h,
            _ => self.estimate(info),
        }
    }

    // -- estimates ----------------------------------------------------------

    fn text_width(&self, info: &RowInfo, lead: f32) -> f32 {
        // The page column: the list width capped, minus the side padding.
        let col = self.width.min(self.m.content_max_width + self.m.content_pad_x * 2.) - self.m.content_pad_x * 2.;
        (col - self.m.indent_per_depth * info.depth as f32 - lead).max(40.)
    }

    /// Guessed number of wrapped lines at calibration 1.
    fn raw_lines(&self, info: &RowInfo, lead: f32, font: f32) -> f32 {
        let per_line = (self.text_width(info, lead) / (font * AVG_CHAR_EM)).max(1.);
        info.chars as f32 / per_line
    }

    fn lines(&self, info: &RowInfo, lead: f32, font: f32) -> f32 {
        let raw = self.raw_lines(info, lead, font) * self.k;
        (raw.ceil() + info.newlines as f32).max(1.)
    }

    fn estimate(&self, info: &RowInfo) -> f32 {
        match info.shape {
            Shape::Fixed(h) => h,
            Shape::Footer => 160.,
            Shape::Header { emoji, extra } => {
                let lines = self.lines(info, 0., self.m.title_size);
                self.m.header_fixed + if emoji { self.m.header_emoji } else { 0. } + lines * self.m.title_line_height + extra
            }
            Shape::Text { lead, chrome, font, line } => chrome + self.lines(info, lead, font) * line,
            Shape::Code { chrome, line } => chrome + (info.newlines as f32 + 1.) * line,
            Shape::Table { chrome, row_h } => chrome + info.chars.max(1) as f32 * row_h,
            Shape::Image { chrome, natural, factor } => {
                let col = self.text_width(info, 0.);
                chrome
                    + match natural {
                        Some(n) => crate::image::display_size(col, n, factor).1,
                        None => crate::image::placeholder_height(col, factor),
                    }
            }
        }
    }

    fn calibrate(&mut self, info: &RowInfo, height: f32) {
        let Shape::Text { lead, chrome, font, line } = info.shape else { return };
        let raw = self.raw_lines(info, lead, font);
        // Only rows that wrap say something about the character width.
        if raw < 1.5 || info.newlines > 0 {
            return;
        }
        let measured = ((height - chrome) / line).max(1.);
        self.sum_measured_lines += measured;
        self.sum_guessed_lines += raw;
        self.k = (self.sum_measured_lines / self.sum_guessed_lines).clamp(0.5, 2.);
        // Re-guess the unmeasured rows only for a real change: it is O(n).
        if (self.k - self.k_applied).abs() > 0.03 * self.k_applied {
            self.rebuild();
        }
    }

    // -- positions ----------------------------------------------------------

    /// Top of `row` from the top of the content.
    pub fn offset_of(&self, row: usize) -> f32 {
        self.h.iter().take(row).sum()
    }

    /// The row at content offset `y` and the offset inside it. Past the end:
    /// the last row, at its bottom.
    pub fn row_at(&self, y: f32) -> (usize, f32) {
        let mut top = 0.;
        for (i, &h) in self.h.iter().enumerate() {
            if y < top + h {
                return (i, (y - top).max(0.));
            }
            top += h;
        }
        match self.h.len() {
            0 => (0, 0.),
            n => (n - 1, self.h[n - 1]),
        }
    }
}

fn same_width(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.5
}

/// Thumb geometry for a viewport of height `vp` scrolled to content offset
/// `pos` out of `total`: (thumb height, thumb top), both relative to the track.
pub fn thumb(vp: f32, total: f32, pos: f32) -> Option<(f32, f32)> {
    let max = total - vp;
    if max <= 0. || vp <= 0. {
        return None;
    }
    let h = (vp * vp / total).clamp(28.0_f32.min(vp), vp);
    let top = (vp - h) * (pos / max).clamp(0., 1.);
    Some((h, top))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metrics() -> Metrics {
        Metrics {
            body_size: 16.,
            body_line_height: 25.6,
            small_size: 12.5,
            code_size: 14.,
            title_size: 38.,
            heading_sizes: [30., 24., 19.5],
            heading_line_height: 1.3,
            indent_per_depth: 24.,
            block_gap: 3.,
            content_max_width: 760.,
            content_pad_x: 48.,
            title_line_height: 46.,
            heading_top: [24., 18., 12.],
            header_fixed: 90.,
            header_emoji: 60.,
            todo_lead: 28.,
        }
    }

    fn para(uid: u64, chars: u32) -> RowInfo {
        RowInfo {
            uid,
            shape: Shape::Text { lead: 0., chrome: 6., font: 16., line: 25.6 },
            depth: 0,
            chars,
            newlines: 0,
        }
    }

    fn page(n: u64, chars: u32) -> Vec<RowInfo> {
        let mut rows = vec![RowInfo { uid: HEADER_UID, shape: Shape::Header { emoji: false, extra: 0. }, depth: 0, chars: 10, newlines: 0 }];
        rows.extend((0..n).map(|i| para(i, chars)));
        rows.push(RowInfo { uid: FOOTER_UID, shape: Shape::Footer, depth: 0, chars: 0, newlines: 0 });
        rows
    }

    #[test]
    fn header_extra_adds_to_the_header_estimate() {
        let mut m = HeightModel::new(metrics());
        m.set_width(900.);
        let header = |extra: f32| RowInfo { uid: HEADER_UID, shape: Shape::Header { emoji: true, extra }, depth: 0, chars: 10, newlines: 0 };
        m.set_rows(vec![header(0.)]);
        let bare = m.height(0);
        m.set_rows(vec![header(180.)]);
        assert!((m.height(0) - bare - 180.).abs() < 0.01);
    }

    #[test]
    fn longer_text_and_narrower_width_estimate_taller() {
        let mut m = HeightModel::new(metrics());
        m.set_width(1000.);
        m.set_rows(vec![para(0, 20), para(1, 400), para(2, 4000)]);
        assert!(m.height(0) < m.height(1) && m.height(1) < m.height(2));
        let wide = m.height(1);
        m.set_width(400.);
        assert!(m.height(1) > wide);
        // one short line: chrome + one line
        m.set_width(1000.);
        assert!((m.height(0) - (6. + 25.6)).abs() < 0.01);
    }

    #[test]
    fn measured_height_replaces_the_estimate_and_total_follows() {
        let mut m = HeightModel::new(metrics());
        m.set_width(900.);
        // short rows do not take part in calibration, so only row 5 changes
        m.set_rows(page(100, 40));
        let before = m.total();
        let est = m.height(5);
        m.record(5, est + 40.);
        assert!((m.total() - (before + 40.)).abs() < 0.01);
        assert!(m.is_measured(5));
        // recording the same height again changes nothing
        m.record(5, est + 40.);
        assert!((m.total() - (before + 40.)).abs() < 0.01);
    }

    #[test]
    fn measured_heights_are_kept_across_row_changes_but_not_across_widths() {
        let mut m = HeightModel::new(metrics());
        m.set_width(900.);
        m.set_rows(page(10, 200));
        m.record(3, 123.);
        // same uids again (e.g. a toggle changed the visible rows)
        m.set_rows(page(10, 200));
        assert_eq!(m.height(3), 123.);
        m.set_width(700.);
        assert!(!m.is_measured(3));
        assert_ne!(m.height(3), 123.);
        // and back: the old width's measurement was replaced, so it is an estimate
        m.record(3, 77.);
        assert_eq!(m.height(3), 77.);
    }

    #[test]
    fn editing_text_drops_the_stale_measurement() {
        let mut m = HeightModel::new(metrics());
        m.set_width(900.);
        m.set_rows(page(3, 100));
        m.record(1, 31.6);
        m.update_text(1, 3000, 0);
        assert!(!m.is_measured(1));
        assert!(m.height(1) > 100.);
    }

    #[test]
    fn calibration_pulls_estimates_towards_what_is_measured() {
        let mut m = HeightModel::new(metrics());
        m.set_width(900.);
        m.set_rows(page(500, 600));
        let guess = m.height(400);
        // pretend the real font is much wider: every measured row has 2x lines
        for r in 1..=40 {
            let lines = (m.height(r) - 6.) / 25.6;
            m.record(r, 6. + (lines * 2.).round() * 25.6);
        }
        assert!(m.height(400) > guess * 1.5, "{} vs {guess}", m.height(400));
    }

    #[test]
    fn row_at_inverts_offset_of() {
        let mut m = HeightModel::new(metrics());
        m.set_width(900.);
        m.set_rows(page(50, 300));
        for row in [0usize, 1, 7, 30, 51] {
            let top = m.offset_of(row);
            let (r, off) = m.row_at(top + 3.);
            assert_eq!(r, row);
            assert!((off - 3.).abs() < 0.01);
        }
        let (r, _) = m.row_at(m.total() + 1000.);
        assert_eq!(r, 51);
    }

    #[test]
    fn tables_and_images_contribute_their_own_heights() {
        let mut m = HeightModel::new(metrics());
        m.set_width(900.);
        let table = |uid, rows| RowInfo { uid, shape: Shape::Table { chrome: 26., row_h: 30. }, depth: 0, chars: rows, newlines: 0 };
        let image = |uid, natural| RowInfo {
            uid,
            shape: Shape::Image { chrome: 6., natural, factor: 0.5 },
            depth: 0,
            chars: 0,
            newlines: 0,
        };
        m.set_rows(vec![table(1, 1), table(2, 5), image(3, None), image(4, Some((1000, 500)))]);
        assert_eq!(m.height(0), 26. + 30.);
        assert_eq!(m.height(1), 26. + 150.);
        // column = min(900, 760 + 96) - 96 = 760; half of it is 380 wide
        assert!((m.height(2) - (6. + 380. * 9. / 16.)).abs() < 0.01);
        assert!((m.height(3) - (6. + 190.)).abs() < 0.01);
        // typing in a table (row count changes) re-guesses just that row
        let total = m.total();
        m.update_text(0, 3, 0);
        assert!((m.total() - (total + 60.)).abs() < 0.01);
        // a measured height wins over the guess and the total follows
        m.record(1, 400.);
        assert_eq!(m.height(1), 400.);
    }

    #[test]
    fn thumb_geometry() {
        assert!(thumb(800., 700., 0.).is_none());
        let (h, top) = thumb(800., 8000., 0.).unwrap();
        assert!((h - 80.).abs() < 0.01 && top == 0.);
        let (h, top) = thumb(800., 8000., 7200.).unwrap();
        assert!((top - (800. - h)).abs() < 0.01);
        // tiny thumbs keep a minimum size
        assert_eq!(thumb(800., 8_000_000., 0.).unwrap().0, 28.);
    }

    /// The scenario of the bug report: on a huge page the thumb must not move
    /// when rows get measured (rows below the viewport), and dragging to a
    /// fraction must land near the same fraction of the content.
    #[test]
    fn thumb_is_stable_while_rows_are_measured_and_drag_lands_where_expected() {
        let n = 10_000u64;
        let mut m = HeightModel::new(metrics());
        m.set_width(1100.);
        // realistic spread of text lengths, deterministic
        let rows: Vec<RowInfo> = std::iter::once(RowInfo { uid: HEADER_UID, shape: Shape::Header { emoji: true, extra: 0. }, depth: 0, chars: 20, newlines: 0 })
            .chain((0..n).map(|i| para(i, 20 + ((i * 7919) % 500) as u32)))
            .chain(std::iter::once(RowInfo { uid: FOOTER_UID, shape: Shape::Footer, depth: 0, chars: 0, newlines: 0 }))
            .collect();
        m.set_rows(rows);
        let vp = 800.;
        // the "real" height of a row: 12% more characters per line than guessed, i.e. a plausible miss
        let real = |m: &HeightModel, row: usize| {
            let est = m.height(row);
            6. + (((est - 6.) / 25.6) * 1.12).ceil() * 25.6
        };
        // Scroll to the middle without measuring anything: thumb at ~50%.
        let (row, off) = m.row_at(m.total() / 2.);
        let pos = m.offset_of(row) + off;
        let (_, top0) = thumb(vp, m.total(), pos).unwrap();
        // The list measures ~40 rows around the viewport.
        for r in row..row + 40 {
            let h = real(&m, r);
            m.record(r, h);
        }
        let pos = m.offset_of(row) + off;
        let (_, top1) = thumb(vp, m.total(), pos).unwrap();
        assert!((top1 - top0).abs() < 2., "thumb jumped by {} px", (top1 - top0).abs());
        // Drag to 25%, 50%, 75%, 100%: the content offset lands where the
        // thumb fraction says, within one viewport.
        for f in [0.0f32, 0.25, 0.5, 0.75, 1.0] {
            let y = f * (m.total() - vp);
            let (r, o) = m.row_at(y);
            let landed = m.offset_of(r) + o;
            assert!((landed - y).abs() <= vp, "f={f}: wanted {y}, landed {landed}");
        }
    }
}
