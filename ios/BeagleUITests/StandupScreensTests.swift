import XCTest

/// The Standup screens against the in-app demo server (`-demo-server`, Debug builds): home → the
/// latest report → a ticket's write-up, the list of every report, and a push's
/// `beagle://standup/<date>` link.
final class StandupScreensTests: XCTestCase {
  override func setUp() {
    continueAfterFailure = false
  }

  @MainActor
  func testLatestReportThenATicketThenTheList() {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()

    XCTAssertTrue(app.navigationBars["Beagle"].waitForExistence(timeout: 10))
    // The row may sit below the fold on a small phone.
    let tool = app.buttons["tool.standup"]
    if !tool.waitForExistence(timeout: 5) || !tool.isHittable { app.swipeUp() }
    XCTAssertTrue(tool.waitForExistence(timeout: 5))
    tool.tap()

    // The latest report: day, headline, overview, then tickets most active first.
    XCTAssertTrue(app.staticTexts["standup.day"].waitForExistence(timeout: 10))
    XCTAssertEqual(app.staticTexts["standup.day"].label, "Friday · 2026-11-20")
    XCTAssertEqual(app.staticTexts["standup.title"].label, "Webhook retries land")
    XCTAssertTrue(app.descendants(matching: .any)["standup.overview"].exists)
    keep(app, "standup-latest")
    let ticket = app.buttons["standup.ticket.ABC-123"]
    if !ticket.isHittable { app.swipeUp() }
    XCTAssertTrue(ticket.waitForExistence(timeout: 5))
    keep(app, "standup-latest-tickets")
    ticket.tap()

    // The ticket: state, links, write-up and its wide diagram.
    XCTAssertTrue(app.staticTexts["standup.ticket.title"].waitForExistence(timeout: 10))
    XCTAssertEqual(app.staticTexts["standup.ticket.title"].label, "Retry webhook deliveries")
    XCTAssertTrue(app.descendants(matching: .any)["standup.ticket.link"].exists)
    let prs = app.descendants(matching: .any).matching(identifier: "standup.ticket.pr")
    XCTAssertEqual(prs.count, 2)
    XCTAssertTrue(app.descendants(matching: .any)["standup.ticket.summary"].exists)
    let diagram = app.descendants(matching: .any)["standup.diagram.01-retry"]
    if !diagram.exists { app.swipeUp() }
    XCTAssertTrue(diagram.waitForExistence(timeout: 5))
    keep(app, "standup-ticket")

    // Back to the latest report, then every report, newest first.
    app.navigationBars.buttons.element(boundBy: 0).tap()
    let all = app.buttons["standup.all"]
    XCTAssertTrue(all.waitForExistence(timeout: 10))
    all.tap()
    XCTAssertTrue(app.buttons["standup.row.2026-11-20"].waitForExistence(timeout: 10))
    XCTAssertTrue(app.buttons["standup.row.2026-11-19"].exists)
    XCTAssertTrue(app.buttons["standup.row.2026-11-18"].exists)
    keep(app, "standup-list")

    // An older report with no headline and no tickets.
    app.buttons["standup.row.2026-11-19"].tap()
    XCTAssertTrue(app.staticTexts["standup.day"].waitForExistence(timeout: 10))
    XCTAssertEqual(app.staticTexts["standup.day"].label, "Thursday · 2026-11-19")
    XCTAssertFalse(app.staticTexts["standup.title"].exists)
  }

  @MainActor
  func testAStandupLinkOpensThatDaysReport() throws {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()
    XCTAssertTrue(app.navigationBars["Beagle"].waitForExistence(timeout: 10))
    app.open(try XCTUnwrap(URL(string: "beagle://standup/2026-11-18")))

    XCTAssertTrue(app.staticTexts["standup.day"].waitForExistence(timeout: 10))
    XCTAssertEqual(app.staticTexts["standup.day"].label, "Wednesday · 2026-11-18")
    XCTAssertTrue(app.buttons["standup.ticket.ABC-118"].waitForExistence(timeout: 10))
    XCTAssertFalse(app.sheets.firstMatch.exists)
  }

  @MainActor
  func testALinkToADayWithNoReportSaysSo() throws {
    let app = XCUIApplication()
    app.launchArguments = ["-demo-server"]
    app.launch()
    XCTAssertTrue(app.navigationBars["Beagle"].waitForExistence(timeout: 10))
    app.open(try XCTUnwrap(URL(string: "beagle://standup/2026-01-01")))

    XCTAssertTrue(
      app.descendants(matching: .any)["standup.missing"].waitForExistence(timeout: 10))
  }

  @MainActor
  private func keep(_ app: XCUIApplication, _ name: String) {
    let shot = XCTAttachment(screenshot: app.screenshot())
    shot.name = name
    shot.lifetime = .keepAlways
    add(shot)
  }
}
