import XCTest

/// Settings → Features against the in-app demo server (`-demo-server`: every tool on at launch;
/// turning a tool off runs a dry run first, and `agent` is busy until forced).
final class FeaturesTests: XCTestCase {
  override func setUp() {
    continueAfterFailure = false
  }

  @MainActor
  private func launch() -> XCUIApplication {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()
    XCTAssertTrue(app.buttons["tool.scout"].waitForExistence(timeout: 10))
    return app
  }

  @MainActor
  private func openFeatures(_ app: XCUIApplication) {
    app.buttons["home.settings"].tap()
    app.buttons["settings.features"].tap()
    XCTAssertTrue(app.navigationBars["Features"].waitForExistence(timeout: 5))
  }

  @MainActor
  private func goHome(_ app: XCUIApplication) {
    app.navigationBars["Features"].buttons.firstMatch.tap()
    app.navigationBars["Settings"].buttons.firstMatch.tap()
    XCTAssertTrue(app.navigationBars["Beagle"].waitForExistence(timeout: 5))
  }

  @MainActor
  private func value(_ app: XCUIApplication, _ id: String) -> String? {
    app.switches["features.toggle.\(id)"].value as? String
  }

  @MainActor
  func testTurningAToolOffHidesItAndOnBringsItBack() {
    let app = launch()
    openFeatures(app)

    // Every tool the Mac lists, crew as Mac only, the core tools as a footnote.
    let rex = app.switches["features.toggle.rex"]
    XCTAssertTrue(rex.waitForExistence(timeout: 10))
    XCTAssertEqual(value(app, "rex"), "1")
    XCTAssertTrue(app.switches["features.toggle.crew"].label.contains("Mac only"))
    snapshot(app, "features-settings")

    // Off asks first, listing what stops on the Mac.
    rex.switches.firstMatch.tap()
    XCTAssertTrue(app.navigationBars["Turn off Rex?"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.staticTexts["features.confirm.step.0"].exists)
    snapshot(app, "features-confirm")
    app.buttons["features.confirm.turnOff"].tap()

    let off = NSPredicate(format: "value == '0'")
    expectation(for: off, evaluatedWith: app.switches["features.toggle.rex"])
    waitForExpectations(timeout: 10)

    // Home no longer lists it.
    goHome(app)
    XCTAssertTrue(app.buttons["tool.scout"].exists)
    XCTAssertFalse(app.buttons["tool.rex"].exists)
    snapshot(app, "features-home-hidden")

    // On is immediate, and home lists it again.
    openFeatures(app)
    app.switches["features.toggle.rex"].switches.firstMatch.tap()
    let on = NSPredicate(format: "value == '1'")
    expectation(for: on, evaluatedWith: app.switches["features.toggle.rex"])
    waitForExpectations(timeout: 10)
    goHome(app)
    XCTAssertTrue(app.buttons["tool.rex"].waitForExistence(timeout: 5))
  }

  @MainActor
  func testALinkToAnOffToolOpensHomeWithABanner() throws {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server", "-demo-features-off", "rex"]
    app.launch()
    XCTAssertTrue(app.buttons["tool.scout"].waitForExistence(timeout: 10))
    XCTAssertFalse(app.buttons["tool.rex"].exists)

    // An old notification's link opens home with a banner, not a dead screen.
    app.open(try XCTUnwrap(URL(string: "beagle://rex/sessions/demo")))
    let banner = app.staticTexts["home.featureOff"]
    XCTAssertTrue(banner.waitForExistence(timeout: 10))
    XCTAssertEqual(banner.label, "Rex is off on your Mac")
    app.buttons["home.featureOff.open"].tap()
    XCTAssertTrue(app.switches["features.toggle.rex"].waitForExistence(timeout: 10))
    XCTAssertEqual(app.switches["features.toggle.rex"].value as? String, "0")
  }

  @MainActor
  func testBusyWorkOffersTurnOffAnyway() {
    let app = launch()
    openFeatures(app)
    let agent = app.switches["features.toggle.agent"]
    XCTAssertTrue(agent.waitForExistence(timeout: 10))

    // The dry run is refused with the Mac's words, and Turn off anyway forces it.
    agent.switches.firstMatch.tap()
    let alert = app.alerts.firstMatch
    XCTAssertTrue(alert.waitForExistence(timeout: 10))
    XCTAssertTrue(
      alert.staticTexts.allElementsBoundByIndex.contains { $0.label.contains("nightly-digest") })
    alert.buttons["Turn off anyway"].tap()

    let off = NSPredicate(format: "value == '0'")
    expectation(for: off, evaluatedWith: app.switches["features.toggle.agent"])
    waitForExpectations(timeout: 10)
    goHome(app)
    XCTAssertFalse(app.buttons["tool.agent"].exists)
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
