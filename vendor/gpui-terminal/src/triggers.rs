use regex::Regex;

/// Compiled trigger rule for matching terminal output streams and highlighting rows.
#[derive(Debug, Clone)]
pub struct CompiledTrigger {
    pub id: u64,
    pub pattern: String,
    pub regex: Regex,
    pub notify: bool,
    pub bell: bool,
    pub color: Option<u32>,
}

impl PartialEq for CompiledTrigger {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.pattern == other.pattern
            && self.notify == other.notify
            && self.bell == other.bell
            && self.color == other.color
    }
}

/// Collection of compiled regex triggers with zero cost when empty.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TriggerSet {
    rules: Vec<CompiledTrigger>,
    has_colors: bool,
}

impl TriggerSet {
    pub fn compile(rules: impl IntoIterator<Item = (u64, String, bool, bool, Option<u32>)>) -> Self {
        let compiled: Vec<CompiledTrigger> = rules
            .into_iter()
            .filter(|(_, pattern, _, _, _)| !pattern.trim().is_empty())
            .filter_map(|(id, pattern, notify, bell, color)| {
                let regex = Regex::new(&pattern).ok()?;
                Some(CompiledTrigger {
                    id,
                    pattern,
                    regex,
                    notify,
                    bell,
                    color,
                })
            })
            .collect();
        let has_colors = compiled.iter().any(|r| r.color.is_some());
        Self {
            rules: compiled,
            has_colors,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    pub fn has_colors(&self) -> bool {
        self.has_colors
    }

    /// Returns all rules whose regex matches `text` (after stripping ANSI escapes).
    pub fn matching_rules(&self, raw: &str) -> Vec<&CompiledTrigger> {
        if self.rules.is_empty() {
            return Vec::new();
        }
        let cleaned = strip_ansi(raw);
        self.rules
            .iter()
            .filter(|rule| rule.regex.is_match(&cleaned))
            .collect()
    }

    /// Returns per-byte RGB highlight color matches for a plain rendered row string.
    /// Empty when no rule has a color or nothing matches.
    pub fn row_highlight_colors(&self, row_text: &str, col_starts: &[usize]) -> Vec<Option<u32>> {
        if !self.has_colors || col_starts.is_empty() {
            return Vec::new();
        }
        let mut out: Vec<Option<u32>> = Vec::new();
        for rule in &self.rules {
            let Some(color) = rule.color else {
                continue;
            };
            for m in rule.regex.find_iter(row_text) {
                if m.start() == m.end() {
                    continue;
                }
                if out.is_empty() {
                    out.resize(col_starts.len(), None);
                }
                for (idx, &byte_pos) in col_starts.iter().enumerate() {
                    if byte_pos >= m.start() && byte_pos < m.end() && out[idx].is_none() {
                        out[idx] = Some(color);
                    }
                }
            }
        }
        out
    }
}

/// Minimal ANSI CSI/OSC stripper for clean trigger regex matching on raw PTY chunks.
fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    let mut prev = '\0';
                    for c in chars.by_ref() {
                        if c == '\x07' || (prev == '\x1b' && c == '\\') {
                            break;
                        }
                        prev = c;
                    }
                }
                Some(_) => {
                    chars.next();
                }
                None => break,
            }
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::TriggerSet;

    #[test]
    fn matches_regex_after_stripping_ansi_sequences() {
        let triggers = TriggerSet::compile([
            (1, "ERROR|FATAL".to_owned(), true, false, Some(0xff5555)),
            (2, "[invalid".to_owned(), true, true, None),
            (3, "WARN".to_owned(), false, true, None),
        ]);
        let hits = triggers.matching_rules("\x1b[31mERROR\x1b[0m: connection refused");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, 1);
        assert!(hits[0].notify);
    }

    #[test]
    fn row_highlight_colors_marks_matching_byte_columns() {
        let triggers = TriggerSet::compile([
            (1, "ERR".to_owned(), false, false, Some(0xff5f56)),
        ]);
        let row = "ok ERR done";
        let col_starts: Vec<usize> = (0..row.len()).collect();
        let colors = triggers.row_highlight_colors(row, &col_starts);
        assert_eq!(colors[0], None);
        assert_eq!(colors[3], Some(0xff5f56));
        assert_eq!(colors[4], Some(0xff5f56));
        assert_eq!(colors[5], Some(0xff5f56));
        assert_eq!(colors[6], None);
    }
}
