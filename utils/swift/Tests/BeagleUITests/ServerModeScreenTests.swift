import BeagleAPI
import BeaglePairing
import BeagleTestSupport
import Foundation
import SwiftUI
import Testing

@testable import BeagleUI

/// Server mode answers, as `beagle serve` sends them.
enum ServerModeJSON {
  static let timed = Data(
    #"{"on":true,"since":"2026-11-25T18:00:00Z","until":"2099-11-25T20:00:00Z","seconds_left":7200,"lid":true}"#
      .utf8)
  static let untimed = Data(
    #"{"on":true,"since":"2026-11-25T18:00:00Z","lid":false,"startup":{"file":"run.sh","running":true}}"#
      .utf8)
  static let off = Data(#"{"on":false,"lid":false}"#.utf8)
  static let boom = Data(#"{"error":{"code":"internal","message":"boom"}}"#.utf8)
}

/// The home screen's server-mode card and the extend sheet it opens.
@MainActor
struct ServerModeScreenTests {
  let stub = StubServer()
  let status = ServerModeStatus()

  func pairing(paired: Bool = true) throws -> Pairing {
    let link = try PairingLink(server: stub.server.absoluteString, token: StubServer.token)
    let pairing = Pairing(tool: "scout", preview: link, session: stub.session)
    if !paired { try pairing.unpair() }
    return pairing
  }

  /// The card in a list, on a screen that presents the extend sheet.
  func show(_ pairing: Pairing) -> Screen {
    Screen(
      List { ServerModeSection(status: status) }
        .serverModeExtendSheet(status)
        .environment(pairing))
  }

  /// Answers `GET /v1/server-mode` with `mode` and an extend with the timed session.
  func serve(_ mode: Data, status code: Int = 200) {
    stub.route { request in
      if request.httpMethod == "POST" { return .init(status: 200, body: ServerModeJSON.timed) }
      return .init(status: code, body: mode)
    }
  }

  @Test func nothingBeforePairing() async throws {
    serve(ServerModeJSON.timed)
    let screen = show(try pairing(paired: false))
    await screen.settle()
    #expect(!screen.shows("home.serverMode"))
    #expect(status.remote.value == nil)
  }

  @Test func aTimedSessionOffersToExtendIt() async throws {
    serve(ServerModeJSON.timed)
    let screen = show(try pairing())
    await screen.settle(until: { status.remote.value != nil })
    #expect(screen.label("home.serverMode.extend") == "Extend server mode")
    #expect(screen.label("home.serverMode.details") == "lid closed ok")
    // The card's button ignores its children for VoiceOver, which in-process activation can't
    // press; its action is `showExtend()`, as a link would.
    status.showExtend()
    await screen.settle()
    #expect(screen.host.presentedViewController != nil)
    // The sheet's own buttons are tested in ExtendSheetScreenTests: a test window has no scene,
    // so a presentation never finishes. Its answer goes to `extended(_:)`.
    status.extended(ExtendSheetScreenTests.timed)
    status.extendShown = false
    #expect(status.remote.value?.until == "2099-11-25T20:00:00Z")
    await screen.close()
  }

  @Test func anUntimedSessionShowsItsStartupFile() async throws {
    serve(ServerModeJSON.untimed)
    let screen = show(try pairing())
    await screen.settle(until: { status.remote.value != nil })
    #expect(screen.label("home.serverMode") == "Server mode: on")
    #expect(screen.label("home.serverMode.details") == "run.sh running")
    #expect(!screen.shows("home.serverMode.extend"))
    await screen.close()
  }

  @Test func aMacThatRefusesTheConnectionIsOff() async throws {
    stub.fail(.cannotConnectToHost)
    let screen = show(try pairing())
    await screen.settle(until: { status.unreachable })
    #expect(screen.label("home.serverMode") == "Server mode: off")
    #expect(screen.label("home.serverMode.details") == ServerModeSection.notAnswering)
    await screen.close()
  }

  @Test func anErrorBeforeAnyAnswerIsUnknown() async throws {
    serve(ServerModeJSON.boom, status: 500)
    let screen = show(try pairing())
    await screen.settle(until: { status.remote.error != nil })
    #expect(screen.label("home.serverMode")?.hasPrefix("Server mode: unknown") == true)
    await screen.close()
  }

  @Test func aLaterErrorShowsUnderTheLastAnswer() async throws {
    let pairing = try pairing()
    let api = try #require(pairing.api)
    serve(ServerModeJSON.off)
    status.reset(for: pairing.selectedID)
    await status.load(api)
    serve(ServerModeJSON.boom, status: 500)
    let screen = show(pairing)
    await screen.settle(until: { status.remote.error != nil })
    #expect(screen.label("home.serverMode") == "Server mode: off")
    #expect(screen.text.contains("The server answered 500: boom"))
    await screen.close()
  }

  @Test func aCancelledLoadKeepsWhatWasThere() async throws {
    let pairing = try pairing()
    let api = try #require(pairing.api)
    serve(ServerModeJSON.off)
    await status.load(api)
    let load = Task { await status.load(api) }
    load.cancel()
    await load.value
    #expect(status.remote.value == ServerMode(on: false))
  }
}
