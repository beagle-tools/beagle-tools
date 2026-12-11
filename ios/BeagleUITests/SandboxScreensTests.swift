import XCTest

/// The Sandbox screens against the in-app demo server (`-demo-server`, Debug builds): home → the
/// runs → a blocked run's status, checkpoint, PRs and traffic, and a push's `beagle://sandbox/<id>`
/// link.
final class SandboxScreensTests: XCTestCase {
  override func setUp() {
    continueAfterFailure = false
  }

  @MainActor
  func testRunsThenABlockedRun() {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()

    let tool = app.buttons["tool.sandbox"]
    XCTAssertTrue(tool.waitForExistence(timeout: 10))
    if !tool.isHittable { app.swipeUp() }
    tool.tap()

    // The list: the running run under Live, the blocked and done ones under Ended.
    XCTAssertTrue(app.navigationBars["Sandbox"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.buttons["sandbox.run.fix-retry-3f9a"].waitForExistence(timeout: 10))
    let blocked = app.buttons["sandbox.run.add-docs-77c1"]
    XCTAssertTrue(blocked.exists)
    XCTAssertTrue(app.buttons["sandbox.run.old-lint-0b2e"].exists)
    keep(app, "sandbox-list")
    blocked.tap()

    // The run: status and why it stopped, the checkpoint, both PRs, the traffic.
    XCTAssertTrue(
      app.descendants(matching: .any)["sandbox.status"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.descendants(matching: .any)["sandbox.stopReason"].exists)
    XCTAssertTrue(app.descendants(matching: .any)["sandbox.checkpoint"].exists)
    keep(app, "sandbox-run")
    let pr = app.descendants(matching: .any)["sandbox.pr.02-api-docs"]
    if !pr.exists { app.swipeUp() }
    XCTAssertTrue(pr.waitForExistence(timeout: 5))
    let traffic = app.descendants(matching: .any)["sandbox.traffic.summary"]
    if !traffic.exists { app.swipeUp() }
    XCTAssertTrue(traffic.waitForExistence(timeout: 5))
    XCTAssertTrue(traffic.label.contains("1 denied"), traffic.label)
  }

  @MainActor
  func testARunLinkOpensThatRun() throws {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()
    XCTAssertTrue(app.navigationBars["Beagle"].waitForExistence(timeout: 10))
    app.open(try XCTUnwrap(URL(string: "beagle://sandbox/add-docs-77c1")))

    XCTAssertTrue(
      app.descendants(matching: .any)["sandbox.status"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.navigationBars["Write the API docs"].waitForExistence(timeout: 5))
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
