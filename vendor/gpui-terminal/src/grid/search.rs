//! Scrollback text search and viewport highlighting.

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::Line;

use super::Grid;

/// A search match within the grid (including scrollback, where `line < 0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchMatch {
    /// Grid line index (`0..rows` for live screen, `-history..0` for
    /// scrollback).
    pub line:      i32,
    pub col_start: usize,
    pub col_end:   usize,
}

/// Visual highlight state for a cell during terminal search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchHighlight {
    None,
    Match,
    Active,
}

#[derive(Default)]
pub(super) struct SearchHighlights {
    matches: Vec<SearchMatch>,
    active:  Option<SearchMatch>,
}

impl SearchHighlights {
    pub(super) fn shift_lines(&mut self, delta: i32, min_line: i32) {
        for m in &mut self.matches {
            m.line -= delta;
        }
        self.matches.retain(|m| m.line >= min_line);

        if let Some(active) = &mut self.active {
            active.line -= delta;
            if active.line < min_line {
                self.active = None;
            }
        }
    }
}

pub(crate) struct SearchRow<'a> {
    matches: &'a [SearchMatch],
    active:  Option<SearchMatch>,
}

impl SearchRow<'_> {
    pub(crate) fn at_column(&self, column: usize) -> SearchHighlight {
        let contains = |m: &SearchMatch| m.col_start <= column && column <= m.col_end;
        if self.active.as_ref().is_some_and(contains) {
            SearchHighlight::Active
        }
        else if self.matches.iter().any(contains) {
            SearchHighlight::Match
        }
        else {
            SearchHighlight::None
        }
    }
}

impl Grid {
    /// Searches the entire terminal buffer (scrollback + visible screen)
    /// case-insensitively and returns all matches in chronological order.
    pub fn search_all(&self, query: &str) -> Vec<SearchMatch> {
        let query_lower = query.to_lowercase();
        if query_lower.is_empty() {
            return Vec::new();
        }
        let history = self.history_size() as i32;
        let rows = self.size().rows as i32;
        let col_len = query_lower.chars().count();
        let mut text = String::with_capacity(self.term.columns());
        let mut found = Vec::new();
        for line in -history..rows {
            text.clear();
            text.extend(self.term.grid()[Line(line)].into_iter().map(|cell| cell.c));
            text.truncate(text.trim_end_matches(' ').len());

            let unicode_lower;
            let lower = if text.is_ascii() {
                text.make_ascii_lowercase();
                text.as_str()
            }
            else {
                unicode_lower = text.to_lowercase();
                unicode_lower.as_str()
            };
            let mut next_byte = 0;
            let mut next_column = 0;
            for (byte_start, matched) in lower.match_indices(query_lower.as_str()) {
                let col_start = next_column + lower[next_byte..byte_start].chars().count();
                next_byte = byte_start + matched.len();
                next_column = col_start + col_len;
                found.push(SearchMatch { line,
                                         col_start,
                                         col_end: next_column - 1 });
            }
        }
        found
    }

    /// Sets the search matches to highlight on the terminal canvas.
    pub fn set_search_highlights(&mut self, mut matches: Vec<SearchMatch>, active: Option<usize>) {
        let active = active.and_then(|idx| matches.get(idx)).copied();
        matches.sort_unstable_by_key(|m| m.line);
        self.search_highlights = SearchHighlights { matches, active };
        self.dirty = true;
    }

    /// Clears all search highlights.
    pub fn clear_search_highlights(&mut self) {
        if !self.search_highlights.matches.is_empty() {
            self.search_highlights = SearchHighlights::default();
            self.dirty = true;
        }
    }

    pub(crate) fn search_highlights_for_row(&self, row: usize) -> SearchRow<'_> {
        let SearchHighlights { matches, active } = &self.search_highlights;
        let line = self.point_at(0, row).line.0;
        let first = matches.partition_point(|m| m.line < line);
        let row_and_later = &matches[first..];
        let len = row_and_later.partition_point(|m| m.line == line);
        SearchRow { matches: &row_and_later[..len],
                    active:  active.filter(|m| m.line == line), }
    }
}
