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
    matches:      Vec<SearchMatch>,
    active_index: Option<usize>,
    line_offset:  i64,
    first_match:  usize,
}

impl SearchHighlights {
    pub(super) fn shift_lines(&mut self, delta: i32, min_line: i32) {
        if self.matches.is_empty() {
            return;
        }

        // Keep the match coordinates from the original search and shift the lookup instead.
        self.line_offset += i64::from(delta);
        let oldest_line = i64::from(min_line) + self.line_offset;
        let expired = |m: &SearchMatch| i64::from(m.line) < oldest_line;
        let remaining = &self.matches[self.first_match..];
        if remaining.first().is_some_and(expired) {
            self.first_match += remaining.partition_point(expired);
            if self.first_match == self.matches.len() {
                *self = Self::default();
                return;
            }
            if self.active_index.is_some_and(|index| index < self.first_match) {
                self.active_index = None;
            }
        }
    }

    fn active_match(&self) -> Option<SearchMatch> {
        self.active_index.map(|index| self.matches[index])
    }

    fn step(&mut self, backwards: bool) -> Option<(usize, usize)> {
        let first = self.first_match;
        let last = self.matches.len().checked_sub(1)?;
        let index = match (self.active_index, backwards) {
            (Some(active), true) if active > first => active - 1,
            (Some(active), false) if active < last => active + 1,
            (_, true) => last,
            (_, false) => first,
        };
        self.active_index = Some(index);
        Some((index - first + 1, last - first + 1))
    }

    fn for_line(&self, line: i32) -> SearchRow<'_> {
        let line = i64::from(line) + self.line_offset;
        let matches = &self.matches[self.first_match..];
        let first = matches.partition_point(|m| i64::from(m.line) < line);
        let row_and_later = &matches[first..];
        let len = row_and_later.partition_point(|m| i64::from(m.line) == line);
        SearchRow { matches: &row_and_later[..len],
                    active:  self.active_match().filter(|m| i64::from(m.line) == line), }
    }
}

pub(crate) struct SearchRow<'a> {
    matches: &'a [SearchMatch],
    active:  Option<SearchMatch>,
}

impl SearchRow<'_> {
    /// Visit columns from left to right. Callers may skip wide-character spacers.
    pub(crate) fn advance_to(&mut self, column: usize) -> SearchHighlight {
        while let Some((first, rest)) = self.matches.split_first() {
            // Matches are ordered by start, including when their ranges overlap.
            if first.col_start > column {
                break;
            }
            if column <= first.col_end {
                if self.active.is_some_and(|m| m.col_start <= column && column <= m.col_end) {
                    return SearchHighlight::Active;
                }
                return SearchHighlight::Match;
            }
            self.matches = rest;
        }
        SearchHighlight::None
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
        let key = |m: &SearchMatch| (m.line, m.col_start, m.col_end);
        let active = active.and_then(|idx| matches.get(idx)).map(key);
        matches.sort_unstable_by_key(key);
        let active_index = active.and_then(|active| matches.binary_search_by_key(&active, key).ok());
        self.search_highlights = SearchHighlights { matches,
                                                      active_index,
                                                      ..SearchHighlights::default() };
        self.mark_dirty();
    }

    /// Highlights a new query and selects its last match. Returns the one-based
    /// position and total, or `None` when the query has no matches.
    pub fn start_search(&mut self, query: &str) -> Option<(usize, usize)> {
        let matches = self.search_all(query);
        let count = matches.len();
        self.search_highlights = SearchHighlights { matches,
                                                      active_index: count.checked_sub(1),
                                                      ..SearchHighlights::default() };
        self.scroll_to_active_search_match();
        self.search_highlights.active_index.map(|_| (count, count))
    }

    /// Selects the next or previous retained match and scrolls it into view.
    /// Returns the one-based position and total.
    pub fn step_search_match(&mut self, backwards: bool) -> Option<(usize, usize)> {
        let position = self.search_highlights.step(backwards)?;
        self.scroll_to_active_search_match();
        Some(position)
    }

    fn scroll_to_active_search_match(&mut self) {
        if let Some(active) = self.search_highlights.active_match()
            && let Ok(line) = i32::try_from(i64::from(active.line) - self.search_highlights.line_offset)
        {
            self.scroll_to_line(line);
        }
        self.mark_dirty();
    }

    /// Clears all search highlights.
    pub fn clear_search_highlights(&mut self) {
        if !self.search_highlights.matches.is_empty() {
            self.search_highlights = SearchHighlights::default();
            self.mark_dirty();
        }
    }

    pub(crate) fn search_highlights_for_row(&self, row: usize) -> SearchRow<'_> {
        let line = self.point_at(0, row).line.0;
        self.search_highlights.for_line(line)
    }
}
