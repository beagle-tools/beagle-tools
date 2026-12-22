#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use super::*;
use crate::model::SectionHeader;

#[test]
fn a_header_round_trips_with_its_body() {
    let header = SectionHeader {
        title: "Globex".to_owned(),
        tag: Some("proposal".to_owned()),
        link: Some("https://example.com/globex".to_owned()),
    };
    let text = render(&header, "Body **here**.\n").unwrap();
    assert!(text.starts_with("+++\ntitle = \"Globex\"\n"), "{text}");
    let (back, body) = parse::<SectionHeader>(&text).unwrap();
    assert_eq!(back, header);
    assert_eq!(body, "Body **here**.\n");
}

#[test]
fn no_header_or_an_unclosed_one_is_all_body() {
    assert_eq!(split("just text\n"), (None, "just text\n"));
    assert_eq!(
        split("+++\ntitle = \"x\"\n"),
        (None, "+++\ntitle = \"x\"\n")
    );
    let (h, body) = parse::<SectionHeader>("plain").unwrap();
    assert_eq!((h, body), (SectionHeader::default(), "plain"));
}

#[test]
fn crlf_headers_parse_and_broken_toml_errors() {
    let (h, body) = parse::<SectionHeader>("+++\r\ntitle = \"A\"\r\n+++\r\n\r\nbody").unwrap();
    assert_eq!((h.title.as_str(), body), ("A", "body"));
    assert!(parse::<SectionHeader>("+++\ntitle = \n+++\nbody").is_err());
}
