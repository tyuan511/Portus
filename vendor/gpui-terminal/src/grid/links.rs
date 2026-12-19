//! Detection of clickable terminal URLs and local file path references.

use std::ops::Range;

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::Column;
use alacritty_terminal::term::cell::Flags;

use crate::grid::Grid;

/// The target of a clickable terminal link or file reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkKind {
    Url(String),
    FilePath {
        path:   String,
        line:   Option<u32>,
        column: Option<u32>,
    },
}

/// The columns one visible row contributes to a link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkSpan {
    pub row:     usize,
    pub columns: Range<usize>,
}

/// A detected clickable link: its target and the cells it covers. A link that
/// fits on one row has a single span; one the terminal soft-wrapped across
/// several rows has a span on each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkMatch {
    pub kind:  LinkKind,
    pub spans: Vec<LinkSpan>,
}

/// One character of a logical line: where it starts in the line's text and
/// the visible cell it occupies.
#[derive(Debug, Clone, Copy)]
struct CellSpan {
    byte:    usize,
    row:     usize,
    column:  usize,
    col_end: usize,
}

struct LogicalLine {
    text:  String,
    cells: Vec<CellSpan>,
}

impl Grid {
    /// Detects a `http(s)://` URL or file path reference under the visible
    /// cell `(column, row)`, searching its whole logical line so a link the
    /// terminal soft-wrapped across rows is found whole from any of them.
    pub(super) fn detected_link_at(&self, column: usize, row: usize) -> Option<LinkMatch> {
        let line = self.logical_line(row);
        if line.text.is_empty() {
            return None;
        }
        find_link_at_column(&line.text, &line.cells, row, column)
    }

    /// The logical line through visible `row`, as one text with each
    /// character's cell: the row, the rows above it that soft-wrap into it,
    /// and the rows below it that it wraps to. Trailing blanks are trimmed.
    fn logical_line(&self, row: usize) -> LogicalLine {
        let size = self.size();
        let mut first_row = row;
        while first_row > 0 && self.row_wraps(first_row - 1) {
            first_row -= 1;
        }
        let mut last_row = first_row;
        while last_row + 1 < size.rows && self.row_wraps(last_row) {
            last_row += 1;
        }

        let mut text = String::new();
        let mut cells = Vec::new();
        let mut trailing_blanks = 0usize;
        for r in first_row..=last_row {
            for (col, cell) in self.row_cells(r).enumerate() {
                // Spacers hold no text: the blank half of a wide character,
                // or the placeholder left when one did not fit at the row's end.
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                let col_end = if cell.flags.contains(Flags::WIDE_CHAR) && col + 1 < size.columns {
                    col + 2
                }
                else {
                    col + 1
                };
                let ch = if cell.c == '\0' { ' ' } else { cell.c };
                cells.push(CellSpan { byte: text.len(), row: r, column: col, col_end });
                text.push(ch);
                // Combining marks ride on the cell before them.
                let mut blank = ch == ' ';
                if let Some(zero_width) = cell.zerowidth() {
                    text.extend(zero_width.iter().copied());
                    blank &= zero_width.is_empty();
                }
                trailing_blanks = if blank { trailing_blanks + 1 } else { 0 };
            }
        }
        // Only the last row can end in blanks, and each is one byte.
        cells.truncate(cells.len() - trailing_blanks);
        text.truncate(text.len() - trailing_blanks);
        LogicalLine { text, cells }
    }

    /// Whether visible `row` soft-wraps into the row below it.
    fn row_wraps(&self, row: usize) -> bool {
        let columns = self.term.columns();
        columns > 0
            && self.term.grid()[self.point_at(0, row).line][Column(columns - 1)]
                .flags
                .contains(Flags::WRAPLINE)
    }
}

/// The cells whose characters start within `byte_start..byte_end`.
fn cells_in_byte_range(
    cells: &[CellSpan],
    byte_start: usize,
    byte_end: usize,
) -> Option<&[CellSpan]> {
    if byte_start >= byte_end {
        return None;
    }
    let first = cells.partition_point(|cell| cell.byte < byte_start);
    let last_plus_one = cells.partition_point(|cell| cell.byte < byte_end);
    (first < last_plus_one).then(|| &cells[first..last_plus_one])
}

/// Whether `cells` covers the visible cell `(row, column)`.
fn covers(cells: &[CellSpan], row: usize, column: usize) -> bool {
    cells
        .iter()
        .any(|cell| cell.row == row && (cell.column..cell.col_end).contains(&column))
}

/// Merges a match's cells into one span per row.
fn spans(cells: &[CellSpan]) -> Vec<LinkSpan> {
    let mut spans: Vec<LinkSpan> = Vec::new();
    for cell in cells {
        match spans.last_mut() {
            Some(last) if last.row == cell.row => last.columns.end = cell.col_end,
            _ => spans.push(LinkSpan { row:     cell.row,
                                       columns: cell.column..cell.col_end }),
        }
    }
    spans
}

fn find_link_at_column(
    line: &str,
    cells: &[CellSpan],
    target_row: usize,
    target_col: usize,
) -> Option<LinkMatch> {
    for scheme in ["https://", "http://"] {
        let mut search_start = 0;
        while let Some(pos) = line[search_start..].find(scheme) {
            let byte_start = search_start + pos;
            let rest = &line[byte_start..];
            let byte_len = rest
                .find(|c: char| {
                    c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`' | ')' | ']' | '}')
                })
                .unwrap_or(rest.len());
            let trimmed = rest[..byte_len].trim_end_matches(['.', ',', ';', ':']);
            if trimmed.len() > scheme.len()
                && let Some(matched) =
                    cells_in_byte_range(cells, byte_start, byte_start + trimmed.len())
                && covers(matched, target_row, target_col)
            {
                return Some(LinkMatch { kind:  LinkKind::Url(trimmed.to_owned()),
                                        spans: spans(matched) });
            }
            search_start = byte_start + byte_len.max(1);
        }
    }

    let mut idx = 0;
    let bytes = line.as_bytes();
    while idx < bytes.len() {
        while idx < bytes.len() && line[idx..].chars().next().is_some_and(char::is_whitespace) {
            idx += line[idx..].chars().next().map_or(1, char::len_utf8);
        }
        if idx >= bytes.len() {
            break;
        }
        let tok_start = idx;
        while idx < bytes.len() && !line[idx..].chars().next().is_some_and(char::is_whitespace) {
            idx += line[idx..].chars().next().map_or(1, char::len_utf8);
        }
        let tok_end = idx;
        if let Some((path, line_num, col_num, trim_s, trim_e)) =
            parse_file_path_token(&line[tok_start..tok_end])
            && let Some(matched) = cells_in_byte_range(cells, tok_start + trim_s, tok_end - trim_e)
            && covers(matched, target_row, target_col)
        {
            return Some(LinkMatch { kind:  LinkKind::FilePath { path,
                                                                line: line_num,
                                                                column: col_num },
                                    spans: spans(matched) });
        }
    }
    None
}

/// A file path token split into its parts: the path, the optional line and
/// column, and how many bytes to trim from the start and end of the token.
type ParsedPath = (String, Option<u32>, Option<u32>, usize, usize);

fn parse_file_path_token(raw: &str) -> Option<ParsedPath> {
    let mut s = raw;
    let mut trim_start = 0usize;
    let mut trim_end = 0usize;

    while let Some(ch) = s.chars().next()
        && matches!(ch, '"' | '\'' | '`' | '(' | '[' | '{' | '<')
    {
        trim_start += ch.len_utf8();
        s = &s[ch.len_utf8()..];
    }
    while let Some(ch) = s.chars().next_back()
        && matches!(ch, '"' | '\'' | '`' | ',' | ';' | '>' | ']' | '}' | ':')
    {
        trim_end += ch.len_utf8();
        s = &s[..s.len() - ch.len_utf8()];
    }
    if s.ends_with('.') && !s.ends_with("..") {
        trim_end += 1;
        s = &s[..s.len() - 1];
    }
    if s.is_empty() || s.contains("://") {
        return None;
    }

    let (base, mut line_num, mut col_num) = split_path_location(s);
    let clean_base = base.trim_end_matches(')');
    if clean_base.len() != base.len() && line_num.is_none() {
        trim_end += base.len() - clean_base.len();
    }
    if line_num.is_none() {
        // Re-check trailing ')' was trimmed from e.g. "(src/main.rs)"
        let (re_base, re_line, re_col) = split_path_location(clean_base);
        line_num = re_line;
        col_num = re_col;
        if !is_likely_file_path(re_base) {
            return None;
        }
        return Some((re_base.to_owned(), line_num, col_num, trim_start, trim_end));
    }
    if !is_likely_file_path(base) {
        return None;
    }
    Some((base.to_owned(), line_num, col_num, trim_start, trim_end))
}

fn split_path_location(s: &str) -> (&str, Option<u32>, Option<u32>) {
    // Support `file(line,col)` / `file(line)`
    if let Some(open) = s.rfind('(')
        && s.ends_with(')')
        && open > 0
    {
        let inner = &s[open + 1..s.len() - 1];
        if let Some((l_str, c_str)) = inner.split_once(',') {
            if let (Ok(l), Ok(c)) = (l_str.trim().parse::<u32>(), c_str.trim().parse::<u32>()) {
                return (&s[..open], Some(l), Some(c));
            }
        }
        else if let Ok(l) = inner.trim().parse::<u32>() {
            return (&s[..open], Some(l), None);
        }
    }
    // Support `file:line:col` / `file:line`
    if let Some((left, last)) = s.rsplit_once(':')
        && let Ok(n1) = last.parse::<u32>()
    {
        if let Some((file_part, line_str)) = left.rsplit_once(':')
            && let Ok(n0) = line_str.parse::<u32>()
            && !file_part.is_empty()
        {
            return (file_part, Some(n0), Some(n1));
        }
        if !left.is_empty() {
            return (left, Some(n1), None);
        }
    }
    (s, None, None)
}

fn is_likely_file_path(path: &str) -> bool {
    const KNOWN_EXTS: &[&str] = &[
        "rs", "ts", "tsx", "js", "jsx", "mjs", "cjs", "py", "go", "toml", "json", "yaml", "yml",
        "md", "c", "h", "cc", "cpp", "hpp", "java", "kt", "swift", "rb", "php", "sh", "zsh",
        "bash", "fish", "sql", "css", "scss", "html", "xml", "txt", "log", "csv", "env", "lock",
        "vue", "svelte", "zig", "lua", "conf", "ini",
    ];
    const KNOWN_NAMES: &[&str] = &["Makefile", "Dockerfile", "Cargo.toml", "Cargo.lock"];

    if path.is_empty()
        || path == "."
        || path == ".."
        || path == "/"
        || path.starts_with("//")
        || path.chars().any(char::is_whitespace)
    {
        return false;
    }
    if path.starts_with('/')
        || path.starts_with("./")
        || path.starts_with("../")
        || path.starts_with("~/")
    {
        let rest = path.trim_start_matches(['/', '.', '~']);
        return !rest.is_empty();
    }
    if path.contains('/') {
        let mut parts = path.split('/');
        let has_nonempty = parts.clone().all(|p| !p.is_empty() || path.ends_with('/'));
        let has_alpha = path.chars().any(|c| c.is_ascii_alphabetic() || c == '_');
        return has_nonempty && has_alpha && parts.next().is_some();
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    if KNOWN_NAMES.contains(&name) {
        return true;
    }
    if let Some((_, ext)) = name.rsplit_once('.')
        && !name.starts_with('.')
    {
        return KNOWN_EXTS.contains(&ext.to_ascii_lowercase().as_str());
    }
    false
}
