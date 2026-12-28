import BeagleAPI
import BeagleTestSupport
import Foundation
import SwiftUI
import Testing

@testable import BeagleUI

/// The extend sheet on its own: its states, a refused extend, cancelling.
@MainActor
struct ExtendSheetScreenTests {
  let stub = StubServer()

  /// Collects the answers the sheet hands back.
  final class Extended {
    var modes: [ServerMode] = []
  }

  func show(_ mode: ServerMode?, api: BeagleAPI?, extended: Extended = Extended()) -> Screen {
    Screen(ServerModeExtendSheet(mode: mode, api: api) { extended.modes.append($0) })
  }

  static let timed = ServerMode(
    on: true, since: "2026-11-25T18:00:00Z", until: "2099-11-25T20:00:00Z", secondsLeft: 7200)

  @Test func checksBeforeTheFirstAnswer() async {
    let screen = show(nil, api: nil)
    await screen.settle()
    #expect(screen.shows("Checking server mode…"))
    #expect(!screen.shows("serverMode.extend.unavailable"))
  }

  @Test func showsWhenTheMacSleepsAndEachNewEnd() async {
    let screen = show(Self.timed, api: stub.api())
    await screen.settle()
    #expect(screen.label("serverMode.extend.summary") == Self.timed.summary)
    #expect(screen.text.contains("The Mac sleeps at"))
    #expect(screen.label("serverMode.extend.1") == "Add 1 hour")
    #expect(screen.label("serverMode.extend.8") == "Add 8 hours")
  }

  @Test func anUntimedSessionSaysWhyItCantBeExtended() async {
    let screen = show(ServerMode(on: true), api: stub.api())
    await screen.settle()
    #expect(
      screen.label("serverMode.extend.unavailable")
        == ServerModeExtendSheet.notExtendable(ServerMode(on: true)))
  }

  @Test func aRefusalStaysInTheSheetInTheMacsWords() async {
    stub.route { _ in
      .init(
        status: 409,
        body: Data(#"{"error":{"code":"not_extendable","message":"restart it"}}"#.utf8))
    }
    let extended = Extended()
    let screen = show(Self.timed, api: stub.api(), extended: extended)
    await screen.settle()
    await screen.tap("serverMode.extend.4")
    await screen.settle(until: { screen.label("serverMode.extend.error") == "restart it" })
    #expect(extended.modes.isEmpty)
  }

  @Test func anExtendHandsBackTheNewState() async {
    stub.route { _ in .init(status: 200, body: ServerModeJSON.timed) }
    let extended = Extended()
    let screen = show(Self.timed, api: stub.api(), extended: extended)
    await screen.settle()
    await screen.tap("serverMode.extend.1")
    await screen.settle(until: { extended.modes.count == 1 })
    #expect(extended.modes.first?.until == "2099-11-25T20:00:00Z")
  }

  @Test func withoutAClientNothingIsSent() async {
    let extended = Extended()
    let screen = show(Self.timed, api: nil, extended: extended)
    await screen.settle()
    await screen.tap("serverMode.extend.1")
    #expect(extended.modes.isEmpty)
    await screen.tap("serverMode.extend.cancel")
  }
}
