//! The command-line lexer on its own: what it splits, keeps and refuses.

#![allow(clippy::unwrap_used)] // a broken fixture should fail loudly

use beagle_sandbox_policy::shell::{parse, Parsed, Simple};

fn words(src: &str) -> Vec<Vec<String>> {
    parse(src)
        .unwrap()
        .commands
        .into_iter()
        .map(|c| c.words)
        .collect()
}

fn err(src: &str) -> String {
    parse(src).unwrap_err()
}

#[test]
fn comments_and_backslashes() {
    assert_eq!(
        words("ls -la # list it\npwd"),
        [vec!["ls", "-la"], vec!["pwd"]]
    );
    assert_eq!(words("touch a\\ b"), [vec!["touch", "a b"]]);
    // A backslash-newline joins the lines.
    assert_eq!(words("echo a\\\nb"), [vec!["echo", "ab"]]);
    assert_eq!(err("echo \\"), "trailing backslash");
}

#[test]
fn process_substitutions_are_nested_and_kept_raw() {
    let p = parse("diff <(ls a) >(wc -l)").unwrap();
    assert_eq!(p.commands[0].words, ["diff", "<(ls a)", ">(wc -l)"]);
    assert_eq!(p.nested, ["ls a", "wc -l"]);
}

#[test]
fn every_redirection_kind() {
    let p = parse("make &> all.log; make &>> more.log; cat <<< word; cat <&3; ls 2>&1 >/dev/null")
        .unwrap();
    let writes: Vec<&[String]> = p.commands.iter().map(|c| c.writes.as_slice()).collect();
    assert_eq!(
        writes,
        [
            &["all.log".to_owned()][..],
            &["more.log".to_owned()][..],
            &[][..],
            &[][..],
            &["/dev/null".to_owned()][..],
        ]
    );
    assert_eq!(err("ls >"), "redirection without a target");
    assert_eq!(err("ls > | wc"), "redirection without a target");
}

#[test]
fn heredocs() {
    // `<<-` strips leading tabs, so a tab-indented delimiter closes it.
    let p = parse("cat <<-EOF > out.txt\n\tbody\n\tEOF\nls").unwrap();
    assert_eq!(
        p,
        Parsed {
            commands: vec![
                Simple {
                    words: vec!["cat".into()],
                    writes: vec!["out.txt".into()],
                },
                Simple {
                    words: vec!["ls".into()],
                    writes: vec![],
                },
            ],
            nested: vec![],
        }
    );
    assert_eq!(err("cat <<EOF"), "heredoc without a body");
    assert_eq!(err("cat <<EOF\nno end"), "heredoc `EOF` is not closed");
    assert_eq!(
        err("cat <<EOF\nrun `id`\nEOF"),
        "heredoc body runs a command substitution; quote the delimiter (<<'EOF')"
    );
}

#[test]
fn double_quotes() {
    assert_eq!(
        words(
            r#"echo "a\$b \x \"q\" \\ c\
d""#
        ),
        [vec!["echo", r#"a$b \x "q" \ cd"#]]
    );
    assert_eq!(err("echo \"abc"), "unterminated double quote");
    assert_eq!(err("echo \"abc\\"), "unterminated double quote");
    assert_eq!(
        err("echo \"`id`\""),
        "backtick command substitution; use $( ) instead"
    );
    assert_eq!(err("echo 'abc"), "unterminated single quote");
}

#[test]
fn dollar_forms() {
    let p = parse("echo ${HOME}/x $ \"${USER}\"").unwrap();
    assert_eq!(p.commands[0].words, ["echo", "${HOME}/x", "$", "${USER}"]);
    assert_eq!(p.nested, Vec::<String>::new());
    assert_eq!(err("echo ${HOME"), "unterminated ${");
}

#[test]
fn substitution_bodies_respect_quotes_escapes_and_inner_parens() {
    let p = parse(r#"echo $(printf ')' "a)\"b" \) (ls))"#).unwrap();
    assert_eq!(p.nested, [r#"printf ')' "a)\"b" \) (ls)"#]);
    assert_eq!(err("echo $(ls"), "unterminated $( or ( )");
}
