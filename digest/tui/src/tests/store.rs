#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // panicking is the correct failure mode in tests

use super::*;
use std::fs;

const NOW: &str = "2026-12-22T09:00:00Z";

fn day(s: &str) -> Day {
    Day::parse(s).unwrap()
}

fn acme() -> Name {
    Name::collection("acme").unwrap()
}

fn header(title: &str, tag: Option<&str>) -> SectionHeader {
    SectionHeader {
        title: title.to_owned(),
        tag: tag.map(str::to_owned),
        link: None,
    }
}

#[test]
fn an_empty_or_missing_root_has_nothing() {
    let store = Store::new("/nonexistent/beagle-digest-test");
    assert_eq!(store.collections(), Vec::<Name>::new());
    assert!(matches!(
        store.latest(&acme()),
        Err(Error::NoSuchCollection(_))
    ));
}

#[test]
fn new_creates_then_retitles_keeping_the_overview() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path());
    let dir = store
        .upsert_doc(&acme(), day("2026-12-22"), Some("First"), None, NOW)
        .unwrap();
    assert_eq!(dir, tmp.path().join("acme/2026-12-22"));
    assert!(dir.join(SECTIONS).is_dir());
    store
        .upsert_doc(
            &acme(),
            day("2026-12-22"),
            None,
            Some("Real overview.\n"),
            NOW,
        )
        .unwrap();
    store
        .upsert_doc(&acme(), day("2026-12-22"), Some("Second"), None, NOW)
        .unwrap();
    let doc = store.load(&acme(), day("2026-12-22")).unwrap();
    assert_eq!(doc.header.title.as_deref(), Some("Second"));
    assert_eq!(doc.header.created.as_deref(), Some(NOW));
    assert_eq!(doc.overview, "Real overview.\n");
}

#[test]
fn sections_keep_their_body_when_the_header_changes() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path());
    let id = Name::section("globex").unwrap();
    // A section on a day with no digest yet creates the digest (untitled).
    let path = store
        .upsert_section(
            &acme(),
            day("2026-12-22"),
            &id,
            &header("Globex", None),
            None,
            NOW,
        )
        .unwrap();
    assert_eq!(path, tmp.path().join("acme/2026-12-22/sections/globex.md"));
    store
        .upsert_section(
            &acme(),
            day("2026-12-22"),
            &id,
            &header("Globex", None),
            Some("Body.\n"),
            NOW,
        )
        .unwrap();
    store
        .upsert_section(
            &acme(),
            day("2026-12-22"),
            &id,
            &header("Globex Corp", Some("won")),
            None,
            NOW,
        )
        .unwrap();
    let doc = store.load(&acme(), day("2026-12-22")).unwrap();
    assert_eq!(doc.header.title, None);
    let s = &doc.sections[0];
    assert_eq!(
        (s.title(), s.header.tag.as_deref()),
        ("Globex Corp", Some("won"))
    );
    assert_eq!(s.body, "Body.\n");
}

#[test]
fn listing_and_loading_order_and_degrade() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path());
    for d in ["2026-12-20", "2026-12-22"] {
        store
            .upsert_doc(&acme(), day(d), Some(&format!("Day {d}")), None, NOW)
            .unwrap();
    }
    for id in ["02-initech", "01-globex"] {
        store
            .upsert_section(
                &acme(),
                day("2026-12-22"),
                &Name::section(id).unwrap(),
                &header(id, None),
                None,
                NOW,
            )
            .unwrap();
    }
    let sections = tmp.path().join("acme/2026-12-22/sections");
    fs::write(sections.join("03-broken.md"), "+++\ntitle = \n+++\nraw").unwrap();
    fs::write(sections.join("04-plain.md"), "no header").unwrap();
    fs::write(sections.join("notes.txt"), "ignored").unwrap();
    fs::create_dir_all(tmp.path().join(".git")).unwrap();
    fs::create_dir_all(tmp.path().join("acme/not-a-date")).unwrap();

    assert_eq!(store.collections(), vec![acme()]);
    assert_eq!(
        store.days(&acme()),
        vec![day("2026-12-22"), day("2026-12-20")]
    );
    assert_eq!(store.latest(&acme()).unwrap(), day("2026-12-22"));
    let rows = store.list_collections();
    assert_eq!(
        (rows[0].digests, rows[0].latest.as_deref()),
        (2, Some("2026-12-22"))
    );
    let docs = store.list_docs(&acme()).unwrap();
    assert_eq!(docs[0].title.as_deref(), Some("Day 2026-12-22"));
    assert_eq!(docs[0].sections, 4);

    let doc = store.load(&acme(), day("2026-12-22")).unwrap();
    let ids: Vec<&str> = doc.sections.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["01-globex", "02-initech", "03-broken", "04-plain"]);
    assert_eq!(doc.warnings.len(), 1, "{:?}", doc.warnings);
    assert!(
        doc.sections[2].body.contains("raw"),
        "a broken header shows everything"
    );
    assert_eq!(doc.sections[3].title(), "04-plain");
    assert!(matches!(
        store.load(&acme(), day("2026-01-01")),
        Err(Error::NoSuchDoc(..))
    ));
}

#[test]
fn show_renders_the_whole_digest() {
    let tmp = tempfile::tempdir().unwrap();
    let store = Store::new(tmp.path());
    store
        .upsert_doc(
            &acme(),
            day("2026-12-22"),
            Some("Pipeline"),
            Some("Overview.\n"),
            NOW,
        )
        .unwrap();
    let mut h = header("Globex", Some("proposal"));
    h.link = Some("https://example.com/globex".to_owned());
    store
        .upsert_section(
            &acme(),
            day("2026-12-22"),
            &Name::section("globex").unwrap(),
            &h,
            Some("Globex body.\n"),
            NOW,
        )
        .unwrap();
    let md = export_markdown(&store.load(&acme(), day("2026-12-22")).unwrap());
    assert_eq!(
        md,
        "# acme — 2026-12-22 — Pipeline\n\nOverview.\n\n---\n\n## Globex\n\n- tag: proposal\n- link: https://example.com/globex\n\nGlobex body.\n\n"
    );
}
