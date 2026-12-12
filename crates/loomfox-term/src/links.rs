//! Links on the screen: OSC 8 hyperlinks the program printed, and plain URLs in the text.
//!
//! An OSC 8 link wins over a URL found in the text. A plain URL may run on across soft-wrapped
//! rows, and trailing punctuation that ends a sentence is not part of it.

use crate::Snapshot;

/// The schemes a link may open with. Others (`javascript:`, `ssh://`, ...) are ignored.
const OPENABLE: &[&str] = &["http://", "https://", "mailto:", "file://"];

/// Where plain-text URLs start.
const PLAIN: &[&str] = &["https://", "http://", "file://"];

/// A link on screen, from `start` to `end` (both `(row, col)`, inclusive) in reading order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub uri: String,
    pub start: (usize, usize),
    pub end: (usize, usize),
}

impl Link {
    /// Whether the cell at `row`, `col` is part of the link.
    pub fn contains(&self, row: usize, col: usize) -> bool {
        (row, col) >= self.start && (row, col) <= self.end
    }
}

/// Whether `uri` uses a scheme a link may open with: http, https, mailto or file.
pub fn is_openable(uri: &str) -> bool {
    OPENABLE.iter().any(|scheme| {
        uri.len() > scheme.len() && uri.get(..scheme.len()).is_some_and(|head| head.eq_ignore_ascii_case(scheme))
    })
}

impl Snapshot {
    /// The openable link under the cell at `row`, `col`, if any.
    pub fn link_at(&self, row: usize, col: usize) -> Option<Link> {
        let cell = self.rows.get(row)?.get(col)?;
        let link = if cell.link != 0 { self.osc8_link(row, col, cell.link) } else { self.plain_link(row, col) }?;
        is_openable(&link.uri).then_some(link)
    }

    /// The run of cells around `row`, `col` that carry the OSC 8 link `id`.
    fn osc8_link(&self, row: usize, col: usize, id: u16) -> Option<Link> {
        let uri = self.links.get(id as usize - 1)?.clone();
        let cols = self.cols.max(1);
        let total = self.rows.len() * cols;
        let has = |at: usize| self.rows[at / cols].get(at % cols).is_some_and(|cell| cell.link == id);
        let here = row * cols + col;
        let (mut first, mut last) = (here, here);
        while first > 0 && has(first - 1) {
            first -= 1;
        }
        while last + 1 < total && has(last + 1) {
            last += 1;
        }
        Some(Link { uri, start: (first / cols, first % cols), end: (last / cols, last % cols) })
    }

    /// A plain `http(s)://` or `file://` URL in the text around `row`, `col`.
    fn plain_link(&self, row: usize, col: usize) -> Option<Link> {
        // The logical line: this row, joined with the rows it wraps from and into.
        let mut top = row;
        while top > 0 && self.wrapped.get(top - 1).copied().unwrap_or(false) {
            top -= 1;
        }
        let mut bottom = row;
        while bottom + 1 < self.rows.len() && self.wrapped.get(bottom).copied().unwrap_or(false) {
            bottom += 1;
        }
        let mut text = Vec::new();
        let mut places = Vec::new();
        for (r, cells) in self.rows.iter().enumerate().take(bottom + 1).skip(top) {
            for (c, cell) in cells.iter().enumerate() {
                if !cell.spacer {
                    text.push(cell.c);
                    places.push((r, c));
                }
            }
        }
        // A click on a wide character's spacer counts as its first half.
        let target = (row, col);
        let here = places.iter().rposition(|&place| place <= target)?;
        let (start, end) = find_urls(&text).into_iter().find(|&(start, end)| start <= here && here < end)?;
        Some(Link { uri: text[start..end].iter().collect(), start: places[start], end: places[end - 1] })
    }
}

/// The plain URLs in `text`, as `[start, end)` character ranges.
fn find_urls(text: &[char]) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let Some(scheme) = PLAIN.iter().find(|scheme| starts_with(&text[at..], scheme)) else {
            at += 1;
            continue;
        };
        let body = at + scheme.chars().count();
        let mut end = body;
        while end < text.len() && url_char(text[end]) {
            end += 1;
        }
        end = trim_end(&text[at..end]) + at;
        if end > body {
            found.push((at, end));
            at = end;
        } else {
            at = body;
        }
    }
    found
}

fn starts_with(text: &[char], scheme: &str) -> bool {
    let mut chars = text.iter();
    scheme.chars().all(|want| chars.next().is_some_and(|got| got.eq_ignore_ascii_case(&want)))
}

/// Characters a plain URL can hold: no spaces, controls, quotes or angle brackets.
fn url_char(c: char) -> bool {
    !c.is_whitespace() && !c.is_control() && !matches!(c, '"' | '\'' | '<' | '>' | '`' | '\u{0}')
}

/// How much of `url` is left once sentence punctuation and unmatched closing brackets are
/// trimmed from its end.
fn trim_end(url: &[char]) -> usize {
    let mut end = url.len();
    while end > 0 {
        let last = url[end - 1];
        let open = match last {
            ')' => Some('('),
            ']' => Some('['),
            '}' => Some('{'),
            _ => None,
        };
        let trim = match open {
            Some(open) => {
                let opened = url[..end].iter().filter(|&&c| c == open).count();
                let closed = url[..end].iter().filter(|&&c| c == last).count();
                closed > opened
            },
            None => matches!(last, '.' | ',' | ';' | ':' | '!' | '?'),
        };
        if !trim {
            break;
        }
        end -= 1;
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn urls(text: &str) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        find_urls(&chars).into_iter().map(|(start, end)| chars[start..end].iter().collect()).collect()
    }

    #[test]
    fn finds_urls_and_trims_what_ends_the_sentence() {
        assert_eq!(urls("see https://example.com/a?b=1)."), ["https://example.com/a?b=1"]);
        assert_eq!(urls("(at http://x.io/wiki/Fox_(animal))"), ["http://x.io/wiki/Fox_(animal)"]);
        assert_eq!(urls("open file:///tmp/a.txt, then"), ["file:///tmp/a.txt"]);
        assert_eq!(urls("\"https://a.dev\" and <https://b.dev>"), ["https://a.dev", "https://b.dev"]);
        assert!(urls("https:// nothing").is_empty());
        assert!(urls("ftp://example.com").is_empty());
    }

    #[test]
    fn only_some_schemes_open() {
        for uri in ["https://a.dev", "HTTP://a.dev", "mailto:fox@loomfox.ai", "file:///tmp/x"] {
            assert!(is_openable(uri), "{uri}");
        }
        for uri in ["javascript:alert(1)", "ssh://host", "https://", "vscode://file/x", ""] {
            assert!(!is_openable(uri), "{uri}");
        }
    }
}
