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

  /// A tap runs the "Open Rex" shortcut: Beagle leaves for Shortcuts, or (no Shortcuts on this
  /// simulator) says why it couldn't.
  @MainActor
  func testTappingASessionRunsTheOpenRexShortcut() {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()

    XCTAssertTrue(app.buttons["tool.rex"].waitForExistence(timeout: 10))
    app.buttons["tool.rex"].tap()
    let row = app.descendants(matching: .any)["rex.session.\(blocked)"]
    XCTAssertTrue(row.waitForExistence(timeout: 10))
    row.tap()

    let alert = app.alerts["Couldn't open Shortcuts"]
    let left = app.wait(for: .runningBackground, timeout: 5)
    XCTAssertTrue(left || alert.waitForExistence(timeout: 5))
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
