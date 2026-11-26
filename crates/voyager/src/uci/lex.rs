//! The lexical layer both directions share (`docs/uci.md` §2–§4): tokens with their byte
//! offsets, raw tails, prefix skipping, and the operand shapes.

use super::UciParseError;
use crate::movegen::Move;

/// One token and where it sits in its line, so a raw tail (§2.3) can be cut from the original
/// text with its whitespace intact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Token<'a> {
    /// The token's text.
    pub text: &'a str,
    /// The byte offset just past its last character.
    pub end: usize,
}

/// Token separators: space and horizontal tab (§2.2 rule 5).
const fn is_separator(c: char) -> bool {
    c == ' ' || c == '\t'
}

/// Strips any trailing `CR`/`LF` bytes (§2.1 rule 2).
pub(super) fn strip_terminator(line: &str) -> &str {
    line.trim_end_matches(['\r', '\n'])
}

/// Splits `line` into tokens (§2.2 rule 6). `line` must already be stripped of its terminator.
pub(super) fn tokenize(line: &str) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    let mut start = None;
    for (i, c) in line.char_indices() {
        match (is_separator(c), start) {
            (true, Some(s)) => {
                tokens.push(Token {
                    text: &line[s..i],
                    end: i,
                });
                start = None;
            }
            (false, None) => start = Some(i),
            _ => {}
        }
    }
    if let Some(s) = start {
        tokens.push(Token {
            text: &line[s..],
            end: line.len(),
        });
    }
    tokens
}

/// The raw tail after `keyword` (§2.3): the rest of the line, less the one separator that ends
/// the keyword.
pub(super) fn raw_tail<'a>(line: &'a str, keyword: &Token<'_>) -> &'a str {
    let rest = &line[keyword.end..];
    rest.strip_prefix(is_separator).unwrap_or(rest)
}

/// Prefix skipping (§2.5 rule 13): the index of the first token in `keywords`. A line with no
/// tokens is [`UciParseError::Empty`], and one with no keyword is [`UciParseError::Unknown`].
pub(super) fn find_keyword(
    tokens: &[Token<'_>],
    keywords: &[&str],
) -> Result<usize, UciParseError> {
    let first = tokens.first().ok_or(UciParseError::Empty)?;
    tokens
        .iter()
        .position(|t| keywords.contains(&t.text))
        .ok_or_else(|| UciParseError::Unknown(first.text.to_owned()))
}

/// A `uint` operand (§4): one or more ASCII digits, saturating at `u64::MAX` (rule 5).
pub(super) fn uint(token: &str) -> Option<u64> {
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(token.bytes().fold(0u64, |acc, b| {
        acc.saturating_mul(10).saturating_add(u64::from(b - b'0'))
    }))
}

/// A `uint` operand narrowed to `u32`, saturating.
pub(super) fn uint32(token: &str) -> Option<u32> {
    uint(token).map(|v| u32::try_from(v).unwrap_or(u32::MAX))
}

/// An `int` operand (§4): an optional `-` and one or more digits, saturating at the `i64` range.
pub(super) fn int(token: &str) -> Option<i64> {
    let (negative, digits) = match token.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, token),
    };
    let magnitude = i64::try_from(uint(digits)?).unwrap_or(i64::MAX);
    Some(if negative { -magnitude } else { magnitude })
}

/// An `int` operand narrowed to `i32`, saturating.
pub(super) fn int32(token: &str) -> Option<i32> {
    int(token).map(|v| i32::try_from(v).unwrap_or(if v < 0 { i32::MIN } else { i32::MAX }))
}

/// A well-formed move token (§3), `0000` included.
pub(super) fn move_token(token: &str) -> Option<Move> {
    token.parse().ok()
}

/// Greedy move list (§6.8 rule 4, §7.7 rule 4): consumes moves from `tokens[*i..]` for as long
/// as they are well-formed.
pub(super) fn greedy_moves(tokens: &[Token<'_>], i: &mut usize) -> Vec<Move> {
    let mut moves = Vec::new();
    while let Some(m) = tokens.get(*i).and_then(|t| move_token(t.text)) {
        moves.push(m);
        *i += 1;
    }
    moves
}

/// Joins token texts with single spaces (§2.2 rule 8).
pub(super) fn join(tokens: &[Token<'_>]) -> String {
    let words: Vec<&str> = tokens.iter().map(|t| t.text).collect();
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(line: &str) -> Vec<&str> {
        tokenize(line).iter().map(|t| t.text).collect()
    }

    #[test]
    fn splits_on_spaces_and_tabs_only() {
        let cases: [(&str, &[&str]); 4] = [
            ("debug on", &["debug", "on"]),
            ("   debug     on", &["debug", "on"]),
            ("\t  debug \t  \t\ton\t", &["debug", "on"]),
            ("c:\\chess\\tb\\4", &["c:\\chess\\tb\\4"]),
        ];
        for (line, expected) in cases {
            assert_eq!(texts(line), expected, "{line:?}");
        }
        assert_eq!(tokenize("  \t "), Vec::new());
    }

    #[test]
    fn raw_tails_keep_their_whitespace() {
        let line = "info string  a  b ";
        let tokens = tokenize(line);
        assert_eq!(raw_tail(line, &tokens[1]), " a  b ");
        let line = "info string";
        assert_eq!(raw_tail(line, &tokenize(line)[1]), "");
    }

    #[test]
    fn operands_saturate() {
        assert_eq!(uint("007"), Some(7));
        assert_eq!(uint("99999999999999999999999"), Some(u64::MAX));
        assert_eq!(uint32("99999999999"), Some(u32::MAX));
        for bad in ["", "-1", "+1", "1.0", "1e3", "x"] {
            assert_eq!(uint(bad), None, "{bad}");
        }
        assert_eq!(int("-14"), Some(-14));
        assert_eq!(int("-99999999999999999999"), Some(-i64::MAX));
        assert_eq!(int32("-99999999999"), Some(i32::MIN));
        assert_eq!(int32("99999999999"), Some(i32::MAX));
        for bad in ["-", "+3", "--3", ""] {
            assert_eq!(int(bad), None, "{bad}");
        }
    }

    #[test]
    fn strips_every_terminator() {
        for line in ["isready\n", "isready\r\n", "isready\r", "isready\n\r"] {
            assert_eq!(strip_terminator(line), "isready");
        }
    }
}
