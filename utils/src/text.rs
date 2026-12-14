//! String truncation, single-line collapsing, first lines and slugs.

/// At most `max` characters (Unicode scalar values, not bytes or graphemes).
///
/// When `text` is longer, the result is its first `max - 1` characters
/// followed by `…`, so the output is exactly `max` characters. `max == 0`
/// on a non-empty string yields `"…"` (one character over the limit).
pub fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_owned()
    } else {
        let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

/// The longest prefix of `s` that is at most `max` bytes and ends on a char
/// boundary. Never appends a marker and never allocates.
pub fn truncate_bytes(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Collapses every whitespace run (including newlines) into a single space,
/// trims both ends, then applies [`truncate_chars`] with `max`.
pub fn one_line(text: &str, max: usize) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&collapsed, max)
}

/// The first line of `text` (trailing whitespace trimmed) and how many
/// lines follow it. A first line longer than `max` characters keeps its
/// first `max` and gets `…` appended (so it is at most `max + 1` long).
pub fn first_line(text: &str, max: usize) -> (String, usize) {
    let mut lines = text.lines();
    let first = lines.next().unwrap_or_default().trim_end();
    let mut out: String = first.chars().take(max).collect();
    if first.chars().count() > max {
        out.push('…');
    }
    (out, lines.count())
}

/// `text` as a slug of at most `max` bytes: ASCII letters and digits
/// lowercased, every other run of characters one `-`, no `-` at either
/// end. A cut lands on the last `-` inside `max` when there is one, so a
/// word is not split. Empty when `text` has no ASCII letter or digit.
pub fn slugify(text: &str, max: usize) -> String {
    let mut slug = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    if slug.len() > max {
        let cut = &slug[..max];
        let keep = match cut.rfind('-') {
            Some(dash) if slug.as_bytes()[max] != b'-' && dash > 0 => dash,
            _ => max,
        };
        slug.truncate(keep);
    }
    slug.trim_end_matches('-').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_chars_keeps_short_strings() {
        assert_eq!(truncate_chars("abc", 3), "abc");
        assert_eq!(truncate_chars("", 0), "");
    }

    #[test]
    fn truncate_chars_cuts_with_ellipsis() {
        assert_eq!(truncate_chars("abcdef", 4), "abc…");
        assert_eq!(truncate_chars("abcdef", 1), "…");
        assert_eq!(truncate_chars("abcdef", 0), "…");
    }

    #[test]
    fn truncate_chars_counts_chars_not_bytes() {
        assert_eq!(truncate_chars("héllo", 5), "héllo");
        assert_eq!(truncate_chars("日本語テキスト", 3), "日本…");
    }

    #[test]
    fn truncate_bytes_respects_char_boundaries() {
        assert_eq!(truncate_bytes("hello", 10), "hello");
        assert_eq!(truncate_bytes("hello", 3), "hel");
        // 'é' is two bytes (1..3); cutting at 2 must back off to 1.
        assert_eq!(truncate_bytes("héllo", 2), "h");
        assert_eq!(truncate_bytes("日本", 2), "");
        assert_eq!(truncate_bytes("日本", 3), "日");
    }

    #[test]
    fn one_line_collapses_whitespace() {
        assert_eq!(one_line("  a\n\tb   c  ", 80), "a b c");
        assert_eq!(one_line("", 5), "");
    }

    #[test]
    fn one_line_truncates_after_collapsing() {
        assert_eq!(one_line("a\n\nb\n\ncdef", 4), "a b…");
    }

    #[test]
    fn first_line_cuts_by_chars_and_counts_the_rest() {
        assert_eq!(first_line("", 5), (String::new(), 0));
        assert_eq!(first_line("short  \n", 10), ("short".to_owned(), 0));
        assert_eq!(first_line("héllo wörld\nb\nc", 5), ("héllo…".to_owned(), 2));
        assert_eq!(first_line("abc\nd", 3), ("abc".to_owned(), 1));
    }

    #[test]
    fn slugify_lowercases_joins_and_cuts_on_a_dash() {
        assert_eq!(
            slugify("Fix the retry: Uploader_2!", 40),
            "fix-the-retry-uploader-2"
        );
        assert_eq!(slugify("  --  ", 40), "");
        assert_eq!(slugify("héllo wörld", 40), "h-llo-w-rld");
        // Over the cap: cut at the last dash, not mid-word.
        assert_eq!(
            slugify("sandbox-pilot-20261214192117-f606e32a", 20),
            "sandbox-pilot"
        );
        // A cut that lands on a word's end keeps the word.
        assert_eq!(slugify("abc-def-ghi", 7), "abc-def");
        // One long word is cut hard.
        assert_eq!(slugify(&"a".repeat(50), 40), "a".repeat(40));
    }
}
