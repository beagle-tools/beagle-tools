// Tests fail loudly on setup errors; unwrap/expect is the clearest way.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

fn args(raw: &[&str]) -> Vec<String> {
    raw.iter().map(|a| (*a).to_owned()).collect()
}

const BASE: [&str; 6] = [
    "--tool",
    "rex",
    "--kind",
    "done",
    "--project",
    "session:01a251ad",
];

#[test]
fn every_flag_is_read_in_both_spellings() {
    let mut all = args(&BASE);
    all.extend(args(&[
        "--project-title=api",
        "--task-title",
        "tests",
        "--title",
        "T",
        "--subtitle=S",
        "--body",
        "hello",
        "--link",
        "beagle://rex",
        "--rex-block-id",
        "block:01a2",
        "--rex-host=laptop",
    ]));
    let e = parse(&all, &mut std::io::empty()).unwrap();
    assert_eq!(
        e,
        Emit {
            tool: "rex".into(),
            kind: "done".into(),
            project: "session:01a251ad".into(),
            project_title: "api".into(),
            task_title: Some("tests".into()),
            title: Some("T".into()),
            subtitle: Some("S".into()),
            body: "hello".into(),
            link: Some("beagle://rex".into()),
            rex_block: Some("block:01a2".into()),
            rex_host: Some("laptop".into()),
        }
    );
}

#[test]
fn a_dash_body_reads_stdin() {
    let mut all = args(&BASE);
    all.extend(args(&["--body", "-"]));
    let e = parse(&all, &mut "line 1\nline 2\n".as_bytes()).unwrap();
    assert_eq!(e.body, "line 1\nline 2\n");
}

#[test]
fn missing_and_unknown_flags_are_refused() {
    assert_eq!(
        parse(
            &args(&["--tool", "rex", "--kind", "done"]),
            &mut std::io::empty()
        )
        .unwrap_err(),
        "--project is required"
    );
    let mut all = args(&BASE);
    all.push("--nope".into());
    assert_eq!(
        parse(&all, &mut std::io::empty()).unwrap_err(),
        "unknown flag `--nope`"
    );
    let mut all = args(&BASE);
    all.push("--body".into());
    assert_eq!(
        parse(&all, &mut std::io::empty()).unwrap_err(),
        "--body needs a value"
    );
}

#[test]
fn usage_errors_exit_two_and_help_succeeds() {
    let run_with = |raw: &[&str]| run(&raw.iter().map(OsString::from).collect::<Vec<_>>());
    assert_eq!(run_with(&["--help"]), ExitCode::SUCCESS);
    assert_eq!(run_with(&["emit", "--help"]), ExitCode::SUCCESS);
    assert_eq!(run_with(&["nope"]), ExitCode::from(2));
    let mut bad_kind: Vec<&str> = BASE.to_vec();
    bad_kind[3] = "nope";
    let mut cmd = vec!["emit"];
    cmd.extend(bad_kind);
    assert_eq!(run_with(&cmd), ExitCode::from(2));
}
