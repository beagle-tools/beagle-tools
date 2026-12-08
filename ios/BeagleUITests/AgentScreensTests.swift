import XCTest

/// The Agent screens against the in-app demo server (`-demo-server`, Debug builds): jobs as
/// workflows → a job's runs → a run and its workflow run → its log.
final class AgentScreensTests: XCTestCase {
  override func setUp() {
    continueAfterFailure = false
  }

  @MainActor
  func testBrowseJobsRunsAndLog() {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()
    openAgent(app)

    // Jobs, grouped by project, each drawn as its steps; agentd is up, so no banner.
    let job = app.buttons["job.acme/ticket"]
    XCTAssertTrue(job.waitForExistence(timeout: 10))
    XCTAssertTrue(app.buttons["job.docs/link-check"].exists)
    XCTAssertFalse(app.descendants(matching: .any)["agent.daemon"].exists)
    snapshot(app, "agent-jobs")

    // Running only hides the jobs with nothing live.
    app.buttons["agent.runningOnly"].tap()
    XCTAssertTrue(app.buttons["job.acme/ticket"].waitForExistence(timeout: 5))
    XCTAssertFalse(app.buttons["job.docs/link-check"].exists)
    app.buttons["agent.runningOnly"].tap()

    // The job: its workflow, then its runs newest first.
    job.tap()
    let live = app.buttons["run.ticket-20261208190640-e5f6e5f6"]
    XCTAssertTrue(live.waitForExistence(timeout: 10))
    XCTAssertTrue(app.buttons["run.ticket-20261207171000-7b8c7b8c"].exists)
    snapshot(app, "agent-job-runs")

    // Yesterday's run: its chain, then the step that failed.
    app.buttons["run.ticket-20261207171000-7b8c7b8c"].tap()
    let failed = app.buttons["chain.implement-20261207171500-5d5e5d5e"]
    XCTAssertTrue(failed.waitForExistence(timeout: 10))
    failed.tap()
    XCTAssertTrue(app.staticTexts["Tests failed in the retry path"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.buttons["chain.report-20261207173000-3e3f3e3f"].exists)
    snapshot(app, "agent-run")

    // Its log is gone: the note says so.
    let log = app.buttons["run.log"]
    reveal(log, in: app)
    log.tap()
    XCTAssertTrue(app.descendants(matching: .any)["log.pruned"].waitForExistence(timeout: 10))

    // The live run's step on implement, and its live log.
    app.navigationBars.buttons.firstMatch.tap()
    app.navigationBars.buttons.firstMatch.tap()
    app.navigationBars.buttons.firstMatch.tap()
    XCTAssertTrue(live.waitForExistence(timeout: 10))
    live.tap()
    let running = app.buttons["chain.implement-20261208190703-a1b2a1b2"]
    XCTAssertTrue(running.waitForExistence(timeout: 10))
    snapshot(app, "agent-run-chain")
    running.tap()
    XCTAssertTrue(
      app.descendants(matching: .any)["run.state"].firstMatch.waitForExistence(timeout: 10))
    reveal(log, in: app)
    log.tap()
    XCTAssertTrue(app.descendants(matching: .any)["log.live"].waitForExistence(timeout: 10))
    snapshot(app, "agent-log")
  }

  @MainActor
  func testShowsTheBannerWhenAgentdIsDown() {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server", "-demo-agentd-stopped"]
    app.launch()
    openAgent(app)

    let banner = app.descendants(matching: .any)["agent.daemon"]
    XCTAssertTrue(banner.waitForExistence(timeout: 10))
    XCTAssertTrue(banner.label.contains("agentd STOPPED"))
    snapshot(app, "agent-daemon-down")

    // Every run, newest first.
    app.buttons["agent.allRuns"].tap()
    XCTAssertTrue(
      app.buttons["run.implement-20261208190703-a1b2a1b2"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.buttons["run.deps-20261208120000-2c2d2c2d"].exists)
  }

  /// Scrolls down until `element` can be tapped (lists load rows lazily).
  @MainActor
  private func reveal(_ element: XCUIElement, in app: XCUIApplication) {
    for _ in 0..<8 where !(element.exists && element.isHittable) { app.swipeUp() }
    XCTAssertTrue(element.isHittable)
  }

  @MainActor
  private func openAgent(_ app: XCUIApplication) {
    XCTAssertTrue(app.navigationBars["Beagle"].waitForExistence(timeout: 10))
    let tool = app.buttons["tool.agent"]
    if !tool.waitForExistence(timeout: 5) || !tool.isHittable { app.swipeUp() }
    tool.tap()
    XCTAssertTrue(app.navigationBars["Agent"].waitForExistence(timeout: 10))
  }

  @MainActor
  private func snapshot(_ app: XCUIApplication, _ name: String) {
    let shot = XCTAttachment(screenshot: app.screenshot())
    shot.name = name
    shot.lifetime = .keepAlways
    add(shot)
  }
}
