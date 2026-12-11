import XCTest

/// The Recap screens against the in-app demo server (`-demo-server`, Debug builds): home → the
/// list → a recap's Summary, Diff and Comments tabs, the archive, and a push's `beagle://recap/…`
/// link.
final class RecapScreensTests: XCTestCase {
  override func setUp() {
    continueAfterFailure = false
  }

  @MainActor
  func testListThenARecapsTabsThenTheArchive() {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()

    let tool = app.buttons["tool.recap"]
    XCTAssertTrue(tool.waitForExistence(timeout: 10))
    if !tool.isHittable { app.swipeUp() }
    tool.tap()

    // The list: recaps grouped by state.
    XCTAssertTrue(app.navigationBars["Recap"].waitForExistence(timeout: 10))
    let recap = app.buttons["recap.row.widgets-42"]
    XCTAssertTrue(recap.waitForExistence(timeout: 10))
    XCTAssertTrue(app.buttons["recap.row.widgets-44"].exists)
    keep(app, "recap-list")
    recap.tap()

    // Summary: header, write-up and the wide diagram.
    XCTAssertTrue(app.staticTexts["recap.title"].waitForExistence(timeout: 10))
    XCTAssertEqual(app.staticTexts["recap.title"].label, "ABC-123: retry webhook deliveries")
    XCTAssertTrue(app.descendants(matching: .any)["recap.summary"].exists)
    let diagram = app.descendants(matching: .any)["recap.diagram.01-retry-loop"]
    if !diagram.exists { app.swipeUp() }
    XCTAssertTrue(diagram.waitForExistence(timeout: 5))
    keep(app, "recap-summary")
    // The wide diagram scrolls sideways rather than wrapping.
    diagram.swipeLeft()
    keep(app, "recap-summary-diagram-scrolled")

    // Diff: files with counts, the truncated banner, and folding a file.
    app.buttons["Diff"].tap()
    XCTAssertTrue(
      app.descendants(matching: .any)["recap.diff.truncated"].waitForExistence(timeout: 10))
    let hooks = app.buttons["recap.diff.file.src/hooks.rs"]
    XCTAssertTrue(hooks.exists)
    let added = app.staticTexts.matching(NSPredicate(format: "label CONTAINS 'Backoff::new(5)'"))
    XCTAssertTrue(added.firstMatch.exists)
    keep(app, "recap-diff")
    hooks.tap()
    keep(app, "recap-diff-folded")
    XCTAssertFalse(added.firstMatch.waitForExistence(timeout: 1))

    // Comments: unread first, chips, and the agent's review flagged out of date.
    app.buttons["Comments"].tap()
    XCTAssertTrue(
      app.descendants(matching: .any)["recap.comments.fetched"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.descendants(matching: .any)["recap.thread.unread.t-901"].exists)
    XCTAssertTrue(app.descendants(matching: .any)["recap.review.stale.t-901"].exists)
    keep(app, "recap-comments")

    // The archive.
    app.navigationBars.buttons.element(boundBy: 0).tap()
    let archive = app.buttons["recap.archived"]
    XCTAssertTrue(archive.waitForExistence(timeout: 10))
    archive.tap()
    XCTAssertTrue(app.navigationBars["Recap archive"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.buttons["recap.row.widgets-30"].waitForExistence(timeout: 10))
    XCTAssertFalse(app.buttons["recap.row.widgets-42"].exists)
    keep(app, "recap-archive")
  }

  @MainActor
  func testARecapWithNothingYetShowsEmptyTabs() {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()
    XCTAssertTrue(app.navigationBars["Beagle"].waitForExistence(timeout: 10))
    app.open(URL(string: "beagle://recap/widgets-45") ?? URL(fileURLWithPath: "/"))

    XCTAssertTrue(
      app.descendants(matching: .any)["recap.summary.empty"].waitForExistence(timeout: 10))
    app.buttons["Diff"].tap()
    XCTAssertTrue(
      app.descendants(matching: .any)["recap.diff.empty"].waitForExistence(timeout: 10))
    app.buttons["Comments"].tap()
    XCTAssertTrue(
      app.descendants(matching: .any)["recap.comments.empty"].waitForExistence(timeout: 10))
    XCTAssertEqual(app.staticTexts["recap.comments.fetched"].label, "Never synced")
  }

  @MainActor
  func testARecapLinkOpensThatRecap() throws {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()
    XCTAssertTrue(app.navigationBars["Beagle"].waitForExistence(timeout: 10))
    app.open(try XCTUnwrap(URL(string: "beagle://recap/widgets-42")))

    XCTAssertTrue(app.staticTexts["recap.title"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.navigationBars["acme/widgets#42"].exists)
    XCTAssertFalse(app.sheets.firstMatch.exists)
  }

  @MainActor
  private func keep(_ app: XCUIApplication, _ name: String) {
    let shot = XCTAttachment(screenshot: app.screenshot())
    shot.name = name
    shot.lifetime = .keepAlways
    add(shot)
  }
}
