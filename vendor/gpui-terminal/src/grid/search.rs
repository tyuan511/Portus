//! Scrollback text search and viewport highlighting.

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::Flags;
use regex::RegexBuilder;

use super::Grid;

/// Search options for terminal buffer queries.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SearchOptions {
    pub case_sensitive: bool,
    pub regex:          bool,
}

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
    matches:         Vec<SearchMatch>,
    match_ids:       Vec<usize>,
    active_index:    Option<usize>,
    active_match_id: Option<usize>,
    line_offset:     i64,
    first_match:     usize,
}

impl SearchHighlights {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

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
                self.active_match_id = None;
            }
        }
    }

    fn active_match(&self) -> Option<SearchMatch> {
        self.active_index.map(|index| self.matches[index])
    }

    fn distinct_match_starts(&self) -> Vec<(usize, usize)> {
        let mut starts = Vec::new();
        let mut last_id = None;
        for idx in self.first_match..self.matches.len() {
            let id = self.match_ids[idx];
            if last_id != Some(id) {
                starts.push((idx, id));
                last_id = Some(id);
            }
        }
        starts
    }

    fn current_logical_position(&self) -> Option<(usize, usize)> {
        let active_id = self.active_match_id?;
        let starts = self.distinct_match_starts();
        let pos = starts.iter().position(|&(_, id)| id == active_id)?;
        Some((pos + 1, starts.len()))
    }

    fn step(&mut self, backwards: bool) -> Option<(usize, usize)> {
        let starts = self.distinct_match_starts();
        let count = starts.len();
        if count == 0 {
            return None;
        }
        let current_pos = self
            .active_match_id
            .and_then(|active_id| starts.iter().position(|&(_, id)| id == active_id));
        let next_pos = match (current_pos, backwards) {
            (Some(pos), true) if pos > 0 => pos - 1,
            (Some(pos), false) if pos + 1 < count => pos + 1,
            (_, true) => count - 1,
            (_, false) => 0,
        };
        let (idx, id) = starts[next_pos];
        self.active_index = Some(idx);
        self.active_match_id = Some(id);
        Some((next_pos + 1, count))
    }

    fn for_line(&self, line: i32) -> SearchRow<'_> {
        let line = i64::from(line) + self.line_offset;
        let matches = &self.matches[self.first_match..];
        let match_ids = &self.match_ids[self.first_match..];
        let first = matches.partition_point(|m| i64::from(m.line) < line);
        let row_and_later = &matches[first..];
        let len = row_and_later.partition_point(|m| i64::from(m.line) == line);
        SearchRow { matches:         &row_and_later[..len],
                    match_ids:       &match_ids[first..first + len],
                    active_match_id: self.active_match_id, }
    }
}

pub(crate) struct SearchRow<'a> {
    matches:         &'a [SearchMatch],
    match_ids:       &'a [usize],
    active_match_id: Option<usize>,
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
                let is_active = self.active_match_id.is_some_and(|active_id| {
                    self.matches
                        .iter()
                        .zip(self.match_ids.iter())
                        .take_while(|(m, _)| m.col_start <= column)
                        .any(|(m, &id)| id == active_id && column <= m.col_end)
                });
                return if is_active {
                    SearchHighlight::Active
                } else {
                    SearchHighlight::Match
                };
            }
            self.matches = rest;
            self.match_ids = &self.match_ids[1..];
        }
        SearchHighlight::None
    }
}

struct CellLoc {
    byte_offset: usize,
    line:        i32,
    col_start:   usize,
    col_end:     usize,
}

impl Grid {
    /// Searches the entire terminal buffer (scrollback + visible screen)
    /// case-insensitively and returns all matches in chronological order.
    pub fn search_all(&self, query: &str) -> Vec<SearchMatch> {
        self.search_spans(query, SearchOptions::default())
            .map(|spans| spans.into_iter().map(|(m, _)| m).collect())
            .unwrap_or_default()
    }

    /// Searches the entire terminal buffer with configurable case sensitivity
    /// and regex matching, including matches across soft-wrapped (`WRAPLINE`)
    /// rows.
    pub fn search_all_with_options(
        &self,
        query: &str,
        options: SearchOptions,
    ) -> Result<Vec<SearchMatch>, String> {
        self.search_spans(query, options)
            .map(|spans| spans.into_iter().map(|(m, _)| m).collect())
    }

    fn search_spans(
        &self,
        query: &str,
        options: SearchOptions,
    ) -> Result<Vec<(SearchMatch, usize)>, String> {
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let pattern = if options.regex {
            query.to_owned()
        } else {
            regex::escape(query)
        };
        let re = RegexBuilder::new(&pattern)
            .case_insensitive(!options.case_sensitive)
            .build()
            .map_err(|err| err.to_string())?;

        let history = self.history_size() as i32;
        let rows = self.size().rows as i32;
        let cols = self.term.columns();
        if cols == 0 {
            return Ok(Vec::new());
        }

        let mut found = Vec::new();
        let mut next_match_id = 0usize;
        let mut logical_text = String::with_capacity(cols);
        let mut cell_locs: Vec<CellLoc> = Vec::with_capacity(cols);

        for line in -history..rows {
            let row = &self.term.grid()[Line(line)];
            let row_wraps = row[Column(cols - 1)].flags.contains(Flags::WRAPLINE);

            let mut row_cells: Vec<(usize, usize, char)> = Vec::with_capacity(cols);
            for (col, cell) in row.into_iter().enumerate() {
                if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                    continue;
                }
                let col_end = if cell.flags.contains(Flags::WIDE_CHAR) && col + 1 < cols {
                    col + 1
                } else {
                    col
                };
                let ch = if cell.c == '\0' { ' ' } else { cell.c };
                row_cells.push((col, col_end, ch));
            }
            if !row_wraps {
                while row_cells.last().is_some_and(|&(_, _, ch)| ch == ' ') {
                    row_cells.pop();
                }
            }
            for (col_start, col_end, ch) in row_cells {
                cell_locs.push(CellLoc {
                    byte_offset: logical_text.len(),
                    line,
                    col_start,
                    col_end,
                });
                logical_text.push(ch);
            }

            if !row_wraps || line == rows - 1 {
                if !logical_text.is_empty() {
                    for mat in re.find_iter(&logical_text) {
                        if mat.start() == mat.end() {
                            continue;
                        }
                        let start_idx = cell_locs.partition_point(|c| c.byte_offset < mat.start());
                        let end_idx = cell_locs.partition_point(|c| c.byte_offset < mat.end());
                        if start_idx >= end_idx {
                            continue;
                        }
                        let match_id = next_match_id;
                        next_match_id += 1;
                        let matched = &cell_locs[start_idx..end_idx];
                        let mut seg_start = 0;
                        while seg_start < matched.len() {
                            let seg_line = matched[seg_start].line;
                            let mut seg_end = seg_start + 1;
                            while seg_end < matched.len() && matched[seg_end].line == seg_line {
                                seg_end += 1;
                            }
                            found.push((
                                SearchMatch {
                                    line: seg_line,
                                    col_start: matched[seg_start].col_start,
                                    col_end: matched[seg_end - 1].col_end,
                                },
                                match_id,
                            ));
                            seg_start = seg_end;
                        }
                    }
                    logical_text.clear();
                    cell_locs.clear();
                }
            }
        }
        Ok(found)
    }

    /// Sets the search matches to highlight on the terminal canvas.
    pub fn set_search_highlights(&mut self, mut matches: Vec<SearchMatch>, active: Option<usize>) {
        let key = |m: &SearchMatch| (m.line, m.col_start, m.col_end);
        let active = active.and_then(|idx| matches.get(idx)).map(key);
        matches.sort_unstable_by_key(key);
        let active_index = active.and_then(|active| matches.binary_search_by_key(&active, key).ok());
        let match_ids = (0..matches.len()).collect();
        self.search_highlights = SearchHighlights { matches,
                                                      match_ids,
                                                      active_index,
                                                      active_match_id: active_index,
                                                      ..SearchHighlights::default() };
        self.mark_dirty();
    }

    /// Highlights a new query and selects its last match. Returns the one-based
    /// position and total, or `None` when the query has no matches.
    pub fn start_search(&mut self, query: &str) -> Option<(usize, usize)> {
        self.start_search_with_options(query, SearchOptions::default())
            .ok()
            .flatten()
    }

    /// Highlights a new query using `options` and selects its last match.
    pub fn start_search_with_options(
        &mut self,
        query: &str,
        options: SearchOptions,
    ) -> Result<Option<(usize, usize)>, String> {
        let mut spans = self.search_spans(query, options)?;
        if spans.is_empty() {
            self.search_highlights = SearchHighlights::default();
            self.mark_dirty();
            return Ok(None);
        }
        let last_match_id = spans.last().map(|(_, id)| *id);
        spans.sort_unstable_by_key(|(m, id)| (m.line, m.col_start, m.col_end, *id));
        let mut matches = Vec::with_capacity(spans.len());
        let mut match_ids = Vec::with_capacity(spans.len());
        for (m, id) in spans {
            matches.push(m);
            match_ids.push(id);
        }
        let active_index = last_match_id
            .and_then(|target| match_ids.iter().position(|&id| id == target));
        self.search_highlights = SearchHighlights { matches,
                                                      match_ids,
                                                      active_index,
                                                      active_match_id: last_match_id,
                                                      ..SearchHighlights::default() };
        self.scroll_to_active_search_match();
        Ok(self.search_highlights.current_logical_position())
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
