import XCTest

/// The Tandem screens against the in-app demo server (`-demo-server`, Debug builds): home → the
/// queue → a reviewed PR and one not reviewed yet, and a push's `beagle://tandem/…` link.
final class TandemScreensTests: XCTestCase {
  override func setUp() {
    continueAfterFailure = false
  }

  @MainActor
  func testQueueThenAReviewedPRThenAPendingOne() {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()

    let tool = app.buttons["tool.tandem"]
    XCTAssertTrue(tool.waitForExistence(timeout: 10))
    if !tool.isHittable { app.swipeUp() }
    tool.tap()

    // The queue: one PR per stage, ready first.
    XCTAssertTrue(app.navigationBars["Tandem"].waitForExistence(timeout: 10))
    let reviewed = app.buttons["tandem.pr.acme/widgets#42"]
    XCTAssertTrue(reviewed.waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["Ready"].exists || app.staticTexts["READY"].exists)
    keep(app, "tandem-queue")
    reviewed.tap()

    // A reviewed PR: header, verdict, summary, comments with a reply and a suggestion.
    XCTAssertTrue(app.staticTexts["tandem.pr.title"].waitForExistence(timeout: 10))
    XCTAssertEqual(app.staticTexts["tandem.pr.title"].label, "ABC-123: retry webhook deliveries")
    XCTAssertTrue(app.descendants(matching: .any)["tandem.pr.verdict"].exists)
    XCTAssertTrue(app.descendants(matching: .any)["tandem.pr.github"].exists)
    XCTAssertTrue(app.staticTexts["Good catch, capping at 5."].waitForExistence(timeout: 5))
    keep(app, "tandem-pr")
    let suggestion = app.descendants(matching: .any)["tandem.comment.suggestion.8c3d4e5f"]
    if !suggestion.exists { app.swipeUp() }
    XCTAssertTrue(suggestion.waitForExistence(timeout: 5))

    // A PR the agent hasn't reviewed: no details, no summary.
    app.navigationBars.buttons.element(boundBy: 0).tap()
    let pending = app.buttons["tandem.pr.acme/docs-site#7"]
    XCTAssertTrue(pending.waitForExistence(timeout: 10))
    pending.tap()
    XCTAssertTrue(
      app.descendants(matching: .any)["tandem.pr.notReviewed"].waitForExistence(timeout: 10))
    XCTAssertFalse(app.descendants(matching: .any)["tandem.pr.github"].exists)
  }

  @MainActor
  func testAPRLinkOpensThatPR() throws {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()
    XCTAssertTrue(app.navigationBars["Beagle"].waitForExistence(timeout: 10))
    app.open(try XCTUnwrap(URL(string: "beagle://tandem/acme/widgets/42")))

    XCTAssertTrue(app.staticTexts["tandem.pr.title"].waitForExistence(timeout: 10))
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
