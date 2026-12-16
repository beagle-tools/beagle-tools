import BeagleAPI
import Foundation
import Testing

@testable import BeagleUI

/// The line under the home screen's server-mode summary.
struct ServerModeSectionTests {
  @Test func offSaysNothingMore() {
    #expect(ServerModeSection.details(ServerMode(on: false, lid: true)) == nil)
    #expect(ServerModeSection.details(ServerMode(on: true)) == nil)
  }

  @Test func aMacWithNothingListeningIsOff() {
    #expect(ServerModeSection.meansOff(APIError.transport(URLError(.cannotConnectToHost))))
    #expect(ServerModeSection.meansOff(APIError.transport(URLError(.timedOut))))
    #expect(!ServerModeSection.meansOff(APIError.transport(URLError(.notConnectedToInternet))))
    #expect(!ServerModeSection.meansOff(APIError.unauthorized))
    #expect(!ServerModeSection.meansOff(CancellationError()))
  }

  @Test func onListsLidStartupAndChecks() {
    let mode = ServerMode(
      on: true, secondsLeft: 60, lid: true,
      startup: .init(file: "run.sh", running: false),
      checks: .init(checkedAt: "2026-11-25T18:00:05Z", ok: 3, warnings: ["w"], failures: []))
    #expect(
      ServerModeSection.details(mode) == "lid closed ok · run.sh exited · checks: 3 ok, 1 ⚠")
  }
}

/// The extend sheet's note when there's nothing to extend.
struct ServerModeExtendSheetTests {
  @Test func saysWhyASessionCantBeExtended() {
    #expect(ServerModeExtendSheet.notExtendable(ServerMode(on: true)).contains("no end time"))
    #expect(ServerModeExtendSheet.notExtendable(ServerMode(on: false)).contains("is off"))
  }

  @Test @MainActor func anotherMacStartsTheStatusOver() {
    let status = ServerModeStatus()
    status.extended(ServerMode(on: true))
    status.extendShown = true
    status.reset(for: "laptop")
    #expect(status.mac == "laptop")
    #expect(status.remote.value == nil)
    #expect(!status.extendShown)
  }
}
