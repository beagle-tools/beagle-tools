import XCTest

/// Several Macs against the in-app demo server (`-demo-server`: two demo Macs, Studio with every
/// tool on and Laptop with RCA and Rex off): the menu at the top switches, Settings → Macs
/// renames and removes.
final class MachinesTests: XCTestCase {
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

  /// Waits until the menu at the top names `label`.
  @MainActor
  private func expectMenu(_ app: XCUIApplication, _ label: String) {
    let menu = app.buttons["home.machine"]
    let named = NSPredicate(format: "label CONTAINS %@", label)
    expectation(for: named, evaluatedWith: menu)
    waitForExpectations(timeout: 10)
  }

  @MainActor
  func testTheMenuSwitchesMacsAndHomeShowsEachOnesTools() {
    let app = launch()
    expectMenu(app, "Studio")
    XCTAssertTrue(app.buttons["tool.rex"].waitForExistence(timeout: 10))

    app.buttons["home.machine"].tap()
    app.buttons["Laptop"].tap()
    expectMenu(app, "Laptop")
    let rex = app.buttons["tool.rex"]
    expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: rex)
    waitForExpectations(timeout: 10)
    XCTAssertTrue(app.buttons["tool.scout"].exists)

    app.buttons["home.machine"].tap()
    app.buttons["Studio"].tap()
    expectMenu(app, "Studio")
    XCTAssertTrue(app.buttons["tool.rex"].waitForExistence(timeout: 10))
  }

  @MainActor
  func testManageMacsRenamesAndRemoves() {
    let app = launch()
    expectMenu(app, "Studio")
    app.buttons["home.machine"].tap()
    app.buttons["machine.manage"].tap()
    XCTAssertTrue(app.navigationBars["Settings"].waitForExistence(timeout: 5))

    // Rename Studio to Desk: the list and the menu follow.
    app.buttons["settings.mac.Studio"].tap()
    let name = app.textFields["mac.name"]
    XCTAssertTrue(name.waitForExistence(timeout: 5))
    name.tap()
    name.typeText("Desk\n")
    XCTAssertTrue(app.navigationBars["Desk"].waitForExistence(timeout: 5))
    app.navigationBars["Desk"].buttons.firstMatch.tap()
    XCTAssertTrue(app.buttons["settings.mac.Desk"].waitForExistence(timeout: 5))

    // Remove Laptop: one Mac is left.
    app.buttons["settings.mac.Laptop"].tap()
    app.buttons["mac.remove"].tap()
    app.buttons["mac.remove.confirm"].firstMatch.tap()
    XCTAssertTrue(app.navigationBars["Settings"].waitForExistence(timeout: 5))
    let laptop = app.buttons["settings.mac.Laptop"]
    expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: laptop)
    waitForExpectations(timeout: 5)
    XCTAssertTrue(app.buttons["settings.mac.Desk"].exists)

    app.navigationBars["Settings"].buttons.firstMatch.tap()
    expectMenu(app, "Desk")
  }
}
