import XCTest

/// The Rex screens against the in-app demo server (`-demo-server`, Debug builds): home → Rex, a
/// tap on a session, and a notification's session link.
final class RexScreensTests: XCTestCase {
  let blocked = "session:01a251ad-b1ef-7c3c-80b1-efb0837c514b"
  let done = "session:01a251ad-c2f0-7d4d-91c2-f0c1948d625c"

  override func setUp() {
    continueAfterFailure = false
  }

  @MainActor
  func testListsOneRowPerSession() {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()

    XCTAssertTrue(app.buttons["tool.rex"].waitForExistence(timeout: 10))
    app.buttons["tool.rex"].tap()
    XCTAssertTrue(app.navigationBars["Rex"].waitForExistence(timeout: 10))
    let first = app.descendants(matching: .any)["rex.session.\(blocked)"]
    XCTAssertTrue(first.waitForExistence(timeout: 10))
    XCTAssertTrue(app.descendants(matching: .any)["rex.session.\(done)"].exists)
    XCTAssertTrue(app.staticTexts["needs you"].exists)
    XCTAssertTrue(app.staticTexts["done"].exists)
    XCTAssertTrue(app.staticTexts["widgets-api"].exists)
    XCTAssertTrue(app.staticTexts["docs-site"].exists)
    XCTAssertFalse(first.isSelected)
    let shot = XCTAttachment(screenshot: app.screenshot())
    shot.name = "rex"
    shot.lifetime = .keepAlways
    add(shot)
  }

  /// A tap asks the Mac to switch Rex to the session, then opens Rex.
  ///
  /// The simulator has no Rex, so the alert says so, and that the Mac (the demo server) queued
  /// the switch.
  @MainActor
  func testTappingASessionAsksTheMacThenOpensRex() {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()

    XCTAssertTrue(app.buttons["tool.rex"].waitForExistence(timeout: 10))
    app.buttons["tool.rex"].tap()
    let row = app.descendants(matching: .any)["rex.session.\(blocked)"]
    XCTAssertTrue(row.waitForExistence(timeout: 10))
    row.tap()

    let alert = app.alerts["Rex isn't installed"]
    XCTAssertTrue(alert.waitForExistence(timeout: 10))
    let queued = NSPredicate(format: "label CONTAINS %@", "Your Mac will switch Rex to widgets-api")
    XCTAssertTrue(alert.staticTexts.matching(queued).firstMatch.exists)
    alert.buttons["OK"].tap()
    XCTAssertFalse(alert.exists)
  }

  @MainActor
  func testASessionLinkHighlightsThatSession() throws {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()
    XCTAssertTrue(app.navigationBars["Beagle"].waitForExistence(timeout: 10))
    app.open(try XCTUnwrap(URL(string: "beagle://rex/sessions/session%3A\(blocked.dropFirst(8))")))

    // home → Rex → the list with that session highlighted; every session still listed.
    let row = app.descendants(matching: .any)["rex.session.\(blocked)"]
    XCTAssertTrue(row.waitForExistence(timeout: 10))
    XCTAssertTrue(app.navigationBars["Rex"].exists)
    XCTAssertTrue(row.isSelected)
    XCTAssertTrue(app.descendants(matching: .any)["rex.session.\(done)"].exists)
    XCTAssertFalse(app.descendants(matching: .any)["rex.session.\(done)"].isSelected)
  }

  @MainActor
  func testALinkToAGoneSessionOpensTheList() throws {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()
    XCTAssertTrue(app.navigationBars["Beagle"].waitForExistence(timeout: 10))
    app.open(try XCTUnwrap(URL(string: "beagle://rex/sessions/session%3Agone")))

    let row = app.descendants(matching: .any)["rex.session.\(blocked)"]
    XCTAssertTrue(row.waitForExistence(timeout: 10))
    XCTAssertFalse(row.isSelected)
    XCTAssertFalse(app.sheets.firstMatch.exists)
  }
}
