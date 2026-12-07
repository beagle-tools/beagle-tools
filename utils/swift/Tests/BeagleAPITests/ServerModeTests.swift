import BeagleTestSupport
import Foundation
import Testing

@testable import BeagleAPI

/// `GET /v1/server-mode`, decoded from answers captured from a real `beagle serve` (Fixtures/).
struct ServerModeTests {
  let stub = StubServer()

  @Test func onDecodesWithTimeLeftAndChecklist() async throws {
    stub.route { request in
      #expect(request.url?.path() == "/v1/server-mode")
      #expect(request.value(forHTTPHeaderField: "Authorization") == "Bearer \(StubServer.token)")
      return .init(status: 200, body: fixture("server-mode-on"))
    }
    let mode = try await stub.api().serverMode()
    #expect(mode.on)
    #expect(Timestamp.date(mode.since) != nil)
    #expect(Timestamp.date(mode.until) != nil)
    #expect(mode.secondsLeft == 7110)
    #expect(!mode.lid)
    #expect(mode.startup == .init(file: "run.sh", running: true))
    #expect(mode.checks?.ok == 3)
    #expect(mode.checks?.warnings.count == 1)
    #expect(mode.checks?.failures.isEmpty == true)
    #expect(mode.summary == "Server mode: on · 2h left")
  }

  @Test func offDecodesWithNothingElse() async throws {
    stub.route { _ in .init(status: 200, body: fixture("server-mode-off")) }
    let mode = try await stub.api().serverMode()
    #expect(mode == ServerMode(on: false))
    #expect(mode.summary == "Server mode: off")
  }

  @Test func timeLeftReadsAtAGlance() {
    #expect(ServerMode.left(7140) == "2h left")
    #expect(ServerMode.left(5400) == "2h left")
    #expect(ServerMode.left(3600) == "1h left")
    #expect(ServerMode.left(1500) == "25m left")
    #expect(ServerMode.left(20) == "1m left")
    #expect(ServerMode.left(0) == "ending now")
    #expect(ServerMode(on: true).summary == "Server mode: on")
  }
}
