#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use super::*;
use crate::model::{Day, Name, OverviewHeader, SectionHeader};

fn text(lines: &[DocLine]) -> String {
    lines
        .iter()
        .map(|l| format!("{l:?}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn doc(title: Option<&str>) -> Doc {
    Doc {
        collection: Name::collection("acme").unwrap(),
        date: Day::parse("2026-12-22").unwrap(),
        header: OverviewHeader {
            title: title.map(str::to_owned),
            created: None,
        },
        overview: "The overview.".to_owned(),
        sections: vec![Section {
            id: "globex".to_owned(),
            header: SectionHeader {
                title: "Globex".to_owned(),
                tag: Some("proposal".to_owned()),
                link: Some("https://example.com/globex".to_owned()),
            },
            body: "Globex body.".to_owned(),
        }],
        warnings: Vec::new(),
    }
}

#[test]
fn the_whole_digest_leads_with_its_title_then_every_section() {
    let t = text(&whole(&doc(Some("Pipeline review"))));
    let title = t.find("Pipeline review").unwrap();
    let overview = t.find("The overview.").unwrap();
    let section = t.find("Globex body.").unwrap();
    assert!(title < overview && overview < section, "{t}");
    assert!(t.contains("[proposal]") && t.contains("https://example.com/globex"));
}

#[test]
fn a_missing_title_is_loud() {
    assert!(text(&overview(&doc(None))).contains(UNTITLED));
    assert!(text(&overview(&doc(Some("  ")))).contains(UNTITLED));
}

#[test]
fn tag_colours_are_stable() {
    assert_eq!(tag_color("proposal"), tag_color("Proposal"));
    assert!(tag_span(None).is_none());
    assert!(text(&section(&doc(None).sections[0])).contains("Globex body."));
}
