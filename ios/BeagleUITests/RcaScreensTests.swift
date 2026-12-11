import XCTest

/// The RCA screens against the in-app demo server (`-demo-server`, Debug builds): home → the
/// list → an RCA's header, sections and diagram → a section's Markdown, the archive, and a push's
/// `beagle://rca/…` link.
final class RcaScreensTests: XCTestCase {
  override func setUp() {
    continueAfterFailure = false
  }

  @MainActor
  func testListThenAnRcaThenASectionThenTheArchive() {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()

    // RCA is the last tool: it may sit below the fold.
    XCTAssertTrue(app.navigationBars["Beagle"].waitForExistence(timeout: 10))
    let tool = app.buttons["tool.rca"]
    for _ in 0..<3 where !(tool.exists && tool.isHittable) { app.swipeUp() }
    XCTAssertTrue(tool.waitForExistence(timeout: 5))
    tool.tap()

    // The list: open RCAs first, then finished, and the folder the Mac couldn't read.
    XCTAssertTrue(app.navigationBars["RCA"].waitForExistence(timeout: 10))
    let full = app.buttons["rca.row.2026-05-12-checkout-timeouts"]
    XCTAssertTrue(full.waitForExistence(timeout: 10))
    XCTAssertTrue(app.buttons["rca.row.2026-12-01-queue-backlog"].exists)
    XCTAssertTrue(app.staticTexts["Open · 3"].exists)
    XCTAssertTrue(app.staticTexts["Finished · 1"].exists)
    XCTAssertFalse(app.buttons["rca.row.2026-10-01-dns-blip"].exists)
    keep(app, "rca-list")
    full.tap()

    // The RCA: header, tickets and PRs, every section, then the wide diagram.
    let title = app.staticTexts["rca.title"]
    XCTAssertTrue(title.waitForExistence(timeout: 10))
    XCTAssertEqual(title.label, "Checkout timeouts during a config rollout")
    XCTAssertTrue(app.descendants(matching: .any)["rca.ticket"].firstMatch.exists)
    XCTAssertTrue(app.descendants(matching: .any)["rca.pr"].firstMatch.exists)
    XCTAssertTrue(
      app.descendants(matching: .any).matching(
        NSPredicate(format: "label CONTAINS 'acme/widgets#42'")
      )
      .firstMatch.exists)
    XCTAssertTrue(app.buttons["rca.section.summary"].exists)
    keep(app, "rca-detail")
    let diagram = app.descendants(matching: .any)["rca.diagram.01-request-path.txt"]
    for _ in 0..<3 where !diagram.isHittable { app.swipeUp() }
    XCTAssertTrue(diagram.waitForExistence(timeout: 5))
    XCTAssertTrue(
      app.staticTexts.matching(NSPredicate(format: "label CONTAINS 'pool: too small'"))
        .firstMatch.waitForExistence(timeout: 10))
    keep(app, "rca-diagram")
    // The wide diagram scrolls sideways rather than wrapping.
    diagram.swipeLeft()
    keep(app, "rca-diagram-scrolled")

    // A section as Markdown.
    let rootCause = app.buttons["rca.section.root-cause"]
    for _ in 0..<3 where !rootCause.isHittable { app.swipeDown() }
    rootCause.tap()
    XCTAssertTrue(app.navigationBars["Root Cause"].waitForExistence(timeout: 10))
    XCTAssertTrue(
      app.descendants(matching: .any)["rca.section.markdown"].waitForExistence(timeout: 10))
    keep(app, "rca-section")

    // The archive.
    app.navigationBars.buttons.element(boundBy: 0).tap()
    app.navigationBars.buttons.element(boundBy: 0).tap()
    let archive = app.buttons["rca.archived"]
    XCTAssertTrue(archive.waitForExistence(timeout: 10))
    archive.tap()
    XCTAssertTrue(app.navigationBars["RCA archive"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.buttons["rca.row.2026-10-01-dns-blip"].waitForExistence(timeout: 10))
    XCTAssertFalse(app.buttons["rca.row.2026-05-12-checkout-timeouts"].exists)
    keep(app, "rca-archive")
  }

  @MainActor
  func testAnRcaLinkOpensThatRcaWithUnwrittenSectionsGreyed() throws {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()
    XCTAssertTrue(app.navigationBars["Beagle"].waitForExistence(timeout: 10))
    app.open(try XCTUnwrap(URL(string: "beagle://rca/2026-12-01-queue-backlog")))

    XCTAssertTrue(app.staticTexts["rca.title"].waitForExistence(timeout: 10))
    XCTAssertFalse(app.sheets.firstMatch.exists)
    XCTAssertTrue(app.buttons["rca.section.summary"].exists)
    XCTAssertTrue(app.buttons["rca.section.log"].exists)
    // Not written yet: shown, but not a link.
    XCTAssertTrue(app.descendants(matching: .any)["rca.section.impact"].exists)
    XCTAssertFalse(app.buttons["rca.section.impact"].exists)
    keep(app, "rca-sparse")
  }

  @MainActor
  private func keep(_ app: XCUIApplication, _ name: String) {
    let shot = XCTAttachment(screenshot: app.screenshot())
    shot.name = name
    shot.lifetime = .keepAlways
    add(shot)
  }
}
