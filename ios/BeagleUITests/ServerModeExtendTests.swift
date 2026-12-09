import XCTest

/// The home screen's server-mode timer and its extend sheet, against the in-app demo server
/// (`-demo-server`: on for two hours, and `POST /v1/server-mode/extend` moves the end).
final class ServerModeExtendTests: XCTestCase {
  override func setUp() {
    continueAfterFailure = false
  }

  @MainActor
  func testTappingTheTimerAndAddingTwoHoursShowsTheNewTime() {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()

    let timer = app.buttons["home.serverMode.extend"]
    XCTAssertTrue(timer.waitForExistence(timeout: 10))
    XCTAssertEqual(timer.label, "Extend server mode")
    XCTAssertEqual(timer.value as? String, "Server mode: on · 2h left")
    snapshot(app, "server-mode-card")
    timer.tap()

    // The sheet: the time left now, and +1h, +2h, +4h, +8h.
    XCTAssertTrue(app.navigationBars["Extend server mode"].waitForExistence(timeout: 5))
    XCTAssertEqual(
      app.staticTexts["serverMode.extend.summary"].label, "Server mode: on · 2h left")
    for hours in [1, 2, 4, 8] {
      XCTAssertTrue(app.buttons["serverMode.extend.\(hours)"].exists, "+\(hours)h")
    }
    snapshot(app, "server-mode-extend-sheet")
    app.buttons["serverMode.extend.2"].tap()

    // The sheet closes and the card shows the Mac's answer at once.
    XCTAssertTrue(app.navigationBars["Extend server mode"].waitForNonExistence(timeout: 10))
    let updated = NSPredicate(format: "value == 'Server mode: on · 4h left'")
    expectation(for: updated, evaluatedWith: timer)
    waitForExpectations(timeout: 5)
  }

  @MainActor
  func testTheExtendLinkOpensTheSheetOnHome() throws {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()
    XCTAssertTrue(app.buttons["tool.scout"].waitForExistence(timeout: 10))
    // From a tool's screen: the link goes home and opens the sheet there.
    app.buttons["tool.scout"].tap()
    XCTAssertTrue(app.navigationBars["Scout"].waitForExistence(timeout: 10))

    app.open(try XCTUnwrap(URL(string: "beagle://server-mode/extend")))

    XCTAssertTrue(app.navigationBars["Extend server mode"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.buttons["serverMode.extend.1"].waitForExistence(timeout: 5))
    app.buttons["serverMode.extend.cancel"].tap()
    XCTAssertTrue(app.navigationBars["Beagle"].waitForExistence(timeout: 5))
    XCTAssertTrue(app.buttons["home.serverMode.extend"].exists)
  }

  /// Keeps a screenshot in the test results, for reviewing the screens.
  @MainActor
  private func snapshot(_ app: XCUIApplication, _ name: String) {
    let shot = XCTAttachment(screenshot: app.screenshot())
    shot.name = name
    shot.lifetime = .keepAlways
    add(shot)
  }
}
