//! Detection of clickable terminal URLs and local file path references.

use std::ops::Range;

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

/// A detected clickable span on a visible terminal row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkMatch {
    pub kind:    LinkKind,
    pub columns: Range<usize>,
}

fn byte_range_to_cols(
    char_spans: &[(usize, usize, usize)],
    byte_start: usize,
    byte_end: usize,
) -> Option<Range<usize>> {
    if byte_start >= byte_end {
        return None;
    }
    let first = char_spans.partition_point(|&(b, _, _)| b < byte_start);
    let last_plus_one = char_spans.partition_point(|&(b, _, _)| b < byte_end);
    if first >= last_plus_one {
        return None;
    }
    Some(char_spans[first].1..char_spans[last_plus_one - 1].2)
}

pub(super) fn find_link_at_column(
    line: &str,
    char_spans: &[(usize, usize, usize)],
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
            let raw = &rest[..byte_len];
            let trimmed = raw.trim_end_matches(['.', ',', ';', ':']);
            if trimmed.len() > scheme.len()
                && let Some(cols) =
                    byte_range_to_cols(char_spans, byte_start, byte_start + trimmed.len())
                && cols.contains(&target_col)
            {
                return Some(LinkMatch { kind:    LinkKind::Url(trimmed.to_owned()),
                                        columns: cols, });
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
            && let Some(cols) =
                byte_range_to_cols(char_spans, tok_start + trim_s, tok_end - trim_e)
            && cols.contains(&target_col)
        {
            return Some(LinkMatch { kind:    LinkKind::FilePath { path,
                                                                  line: line_num,
                                                                  column: col_num },
                                    columns: cols, });
        }
    }
    None
}

fn parse_file_path_token(raw: &str) -> Option<(String, Option<u32>, Option<u32>, usize, usize)> {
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
