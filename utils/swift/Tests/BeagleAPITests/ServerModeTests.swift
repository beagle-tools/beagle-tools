import BeagleTestSupport
import Foundation
import Testing

@testable import BeagleAPI

/// `GET /v1/server-mode` and `POST /v1/server-mode/extend`, decoded from answers captured from a real `beagle serve` (Fixtures/).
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

  @Test func extendPostsTheHoursAndDecodesTheNewState() async throws {
    stub.route { request in
      #expect(request.httpMethod == "POST")
      #expect(request.url?.path() == "/v1/server-mode/extend")
      #expect(request.value(forHTTPHeaderField: "Authorization") == "Bearer \(StubServer.token)")
      #expect(request.value(forHTTPHeaderField: "Content-Type") == "application/json")
      let sent = try? JSONSerialization.jsonObject(with: requestBody(request)) as? [String: Double]
      #expect(sent == ["hours": 2])
      // 200 answers exactly like GET /v1/server-mode.
      return .init(status: 200, body: fixture("server-mode-on"))
    }
    let mode = try await stub.api().extendServerMode(hours: 2)
    #expect(mode.on)
    #expect(mode.secondsLeft == 7110)
    #expect(mode.canExtend)
  }

  @Test func aRefusalShowsTheMacsMessageAsIs() async {
    let refusal =
      "this session has no end time (started without -t): it already runs until "
      + "'beagle server-mode off', so there is nothing to extend"
    stub.route { _ in
      .init(
        status: 409,
        body: Data(#"{"error":{"code":"not_extendable","message":"\#(refusal)"}}"#.utf8))
    }
    let error = await #expect(throws: APIError.self) {
      try await stub.api().extendServerMode(hours: 1)
    }
    #expect(error == .server(status: 409, code: "not_extendable", message: refusal))
    #expect(ServerMode.extendFailure(error ?? .badResponse) == refusal)
  }

  @Test func otherFailuresReadAsUsual() {
    let bad = APIError.server(status: 400, code: "bad_request", message: "hours must be ≤ 24")
    #expect(ServerMode.extendFailure(bad) == "The server answered 400: hours must be ≤ 24")
    #expect(ServerMode.extendFailure(APIError.unauthorized).contains("beagle serve pair"))
    let offline = APIError.transport(URLError(.notConnectedToInternet))
    #expect(ServerMode.extendFailure(offline) == "This phone is offline.")
  }

  @Test func onlyATimedSessionCanBeExtended() {
    #expect(ServerMode(on: true, until: "2026-12-08T17:26:00Z", secondsLeft: 60).canExtend)
    #expect(!ServerMode(on: true).canExtend)
    #expect(!ServerMode(on: false).canExtend)
  }

  @Test func theNewEndCountsFromTheLaterOfUntilAndNow() throws {
    let now = try #require(Timestamp.date("2026-12-08T17:00:00Z"))
    let later = ServerMode(on: true, until: "2026-12-08T17:30:00Z")
    #expect(later.end(extendedBy: 2, now: now) == Timestamp.date("2026-12-08T19:30:00Z"))
    let past = ServerMode(on: true, until: "2026-12-08T16:59:00Z")
    #expect(past.end(extendedBy: 1, now: now) == Timestamp.date("2026-12-08T18:00:00Z"))
    #expect(ServerMode(on: true).end(extendedBy: 1, now: now) == nil)
  }
}

/// A request's body: URLProtocol sees it as a stream, never `httpBody`.
private func requestBody(_ request: URLRequest) -> Data {
  if let data = request.httpBody { return data }
  guard let stream = request.httpBodyStream else { return Data() }
  stream.open()
  defer { stream.close() }
  var data = Data()
  var buffer = [UInt8](repeating: 0, count: 4096)
  while stream.hasBytesAvailable {
    let read = stream.read(&buffer, maxLength: buffer.count)
    if read <= 0 { break }
    data.append(buffer, count: read)
  }
  return data
}
