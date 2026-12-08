import XCTest

/// The Rex screens against the in-app demo server (`-demo-server`, Debug builds): home → Rex, and
/// a notification's session link.
final class RexScreensTests: XCTestCase {
  override func setUp() {
    continueAfterFailure = false
  }

  @MainActor
  func testListsEventsNewestFirst() {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()

    XCTAssertTrue(app.buttons["tool.rex"].waitForExistence(timeout: 10))
    app.buttons["tool.rex"].tap()
    XCTAssertTrue(app.navigationBars["Rex"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.descendants(matching: .any)["rex.event.3"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["needs you"].exists)
    XCTAssertTrue(app.staticTexts["docs-site"].exists)
    let shot = XCTAttachment(screenshot: app.screenshot())
    shot.name = "rex"
    shot.lifetime = .keepAlways
    add(shot)
  }

  @MainActor
  func testASessionLinkOpensThatSession() throws {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()
    XCTAssertTrue(app.navigationBars["Beagle"].waitForExistence(timeout: 10))
    app.open(
      try XCTUnwrap(
        URL(string: "beagle://rex/sessions/session%3A01a251ad-b1ef-7c3c-80b1-efb0837c514b")))

    // home → Rex → the session, titled with its name once it loads; only its events.
    XCTAssertTrue(app.navigationBars["widgets-api"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.descendants(matching: .any)["rex.event.1"].exists)
    XCTAssertFalse(app.descendants(matching: .any)["rex.event.2"].exists)
    app.navigationBars.buttons.firstMatch.tap()
    XCTAssertTrue(app.navigationBars["Rex"].waitForExistence(timeout: 5))
  }
}
