//! The tiny template language of the role prompts.
//!
//! - `{{name}}` is replaced by a value.
//! - `{{if flag}}…{{end}}` and `{{if flag}}…{{else}}…{{end}}` keep one
//!   branch; `{{if !flag}}` negates. Blocks don't nest.
//! - A tag alone on its line takes its line break with it, so block tags on
//!   their own lines leave no blank lines behind.
//!
//! An unknown name or flag is left in the text as written, so a test that
//! looks for a leftover `{{` catches it.

/// Renders `template`: blocks first, then values.
pub(crate) fn fill(
    template: &str,
    value: &dyn Fn(&str) -> Option<String>,
    flag: &dyn Fn(&str) -> Option<bool>,
) -> String {
    substitute(&blocks(template, flag), value)
}

/// Keeps the chosen branch of every `{{if}}` block.
fn blocks(text: &str, flag: &dyn Fn(&str) -> Option<bool>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut offset = 0; // of `rest` within `text`
    while let Some(at) = rest.find("{{if ") {
        let open = offset + at;
        let Some(close) = text[open..].find("}}").map(|c| open + c + 2) else {
            break;
        };
        let name = text[open + 5..close - 2].trim();
        let (wanted, name) = match name.strip_prefix('!') {
            Some(n) => (false, n.trim()),
            None => (true, name),
        };
        let parts = flag(name).and_then(|on| {
            let body_start = after_tag(text, open, close);
            let end = text[close..].find("{{end}}").map(|e| close + e)?;
            let else_at = text[close..end].find("{{else}}").map(|e| close + e);
            let after_end = after_tag(text, end, end + 7);
            let (yes, no) = match else_at {
                Some(e) => (&text[body_start..e], &text[after_tag(text, e, e + 8)..end]),
                None => (&text[body_start..end], ""),
            };
            Some((if on == wanted { yes } else { no }, after_end))
        });
        out.push_str(&text[offset..open]);
        if let Some((kept, next)) = parts {
            out.push_str(kept);
            offset = next;
        } else {
            // Unknown flag or no `{{end}}`: keep the tag as written.
            out.push_str(&text[open..close]);
            offset = close;
        }
        rest = &text[offset..];
    }
    out.push_str(rest);
    out
}

/// Where the text after the tag `text[start..end]` begins: past its line
/// break when the tag is alone on its line.
fn after_tag(text: &str, start: usize, end: usize) -> usize {
    let line_start = start == 0 || text.as_bytes()[start - 1] == b'\n';
    if line_start && text.as_bytes().get(end) == Some(&b'\n') {
        end + 1
    } else {
        end
    }
}

/// Replaces every known `{{name}}`.
fn substitute(text: &str, value: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find("{{") {
        out.push_str(&rest[..open]);
        let tail = &rest[open..];
        let found = tail
            .find("}}")
            .and_then(|c| value(tail[2..c].trim()).map(|v| (c, v)));
        if let Some((close, v)) = found {
            out.push_str(&v);
            rest = &tail[close + 2..];
        } else {
            out.push_str("{{");
            rest = &tail[2..];
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::fill;

    fn render(text: &str) -> String {
        fill(
            text,
            &|n| (n == "x").then(|| "X".to_owned()),
            &|n| match n {
                "on" => Some(true),
                "off" => Some(false),
                _ => None,
            },
        )
    }

    #[test]
    fn values_and_unknown_names() {
        assert_eq!(render("a {{x}} {{ x }} {{y}} {{"), "a X X {{y}} {{");
    }

    #[test]
    fn blocks_keep_one_branch_and_take_their_lines() {
        assert_eq!(render("a{{if on}}1{{else}}2{{end}}b"), "a1b");
        assert_eq!(render("a{{if off}}1{{else}}2{{end}}b"), "a2b");
        assert_eq!(render("a{{if !off}}1{{end}}b{{if off}}2{{end}}"), "a1b");
        assert_eq!(
            render("top\n{{if off}}\nyes\n{{else}}\nno\n{{end}}\nend\n"),
            "top\nno\nend\n"
        );
        // A value can't open a block: blocks are resolved first.
        assert_eq!(render("{{if on}}{{x}}{{end}}"), "X");
    }

    #[test]
    fn unknown_flags_and_open_blocks_stay_visible() {
        assert_eq!(render("{{if what}}a{{end}}"), "{{if what}}a{{end}}");
        assert_eq!(render("{{if on}}a"), "{{if on}}a");
    }
}
