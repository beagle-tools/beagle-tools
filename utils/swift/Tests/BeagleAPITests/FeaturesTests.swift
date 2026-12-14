import BeagleTestSupport
import Foundation
import Testing

@testable import BeagleAPI

/// `GET /v1/features` and `PUT /v1/features/{id}`, decoded from answers captured from a real
/// `beagle serve` (Fixtures/).
struct FeaturesTests {
  let stub = StubServer()

  @Test func theListDecodesInTheMacsOrder() async throws {
    stub.route { request in
      #expect(request.url?.path() == "/v1/features")
      #expect(request.value(forHTTPHeaderField: "Authorization") == "Bearer \(StubServer.token)")
      return .init(status: 200, body: fixture("features"))
    }
    let list = try await stub.api().features()
    #expect(
      list.features.map(\.id) == [
        "agent", "crew", "rca", "recap", "rex", "sandbox", "scout", "standup", "tandem", "serve",
        "server-mode",
      ])
    #expect(!list.isOn("rca"))
    #expect(list.isOn("scout"))
    #expect(list.isOn("something-newer"))
    #expect(list.core.map(\.name) == ["Server", "Server mode"])
    #expect(list.switchable.count == 9)
    let crew = try #require(list.features.first { $0.id == "crew" })
    #expect(crew.needs == ["scout"])
    #expect(list.features.first { $0.id == "scout" }?.neededBy == ["crew"])
    #expect(list.problems.isEmpty)
  }

  @Test func anOlderMacWithoutSwitchesHasEverythingOn() async throws {
    stub.route { _ in .init(status: 404, body: fixture("error-not-found")) }
    let list = try await stub.api().features()
    #expect(list == .allOn)
    #expect(list.isOn("rca"))
  }

  @Test func otherFailuresStillThrow() async {
    stub.route { _ in .init(status: 401, body: fixture("error-unauthorized")) }
    await #expect(throws: APIError.unauthorized) { try await stub.api().features() }
  }

  @Test func aDryRunSendsItsFlagsAndWaitsLong() async throws {
    stub.route { request in
      #expect(request.httpMethod == "PUT")
      #expect(request.url?.path() == "/v1/features/standup")
      #expect(request.value(forHTTPHeaderField: "Content-Type") == "application/json")
      #expect(request.timeoutInterval == BeagleAPI.switchTimeout)
      let body = try? JSONSerialization.jsonObject(with: requestBody(request)) as? [String: Bool]
      #expect(body == ["on": false, "dry_run": true, "force": true])
      return .init(status: 200, body: fixture("feature-dry-run"))
    }
    let change = try await stub.api().setFeature("standup", on: false, dryRun: true, force: true)
    #expect(change.dryRun)
    #expect(change.actions == [.init(what: "standup off", message: "standup is off")])
    #expect(change.steps.isEmpty)
    #expect(change.notes.isEmpty)
    #expect(change.list.features.count == 11)
  }

  @Test func onlyOnIsSentByDefault() async throws {
    stub.route { request in
      let body = try? JSONSerialization.jsonObject(with: requestBody(request)) as? [String: Bool]
      #expect(body == ["on": true])
      return .init(status: 200, body: fixture("feature-dry-run"))
    }
    _ = try await stub.api().setFeature("rca", on: true)
  }

  @Test func stepsLeaveOutNotesAndTheSwitchLines() throws {
    let json = """
      {"features":[{"id":"crew","name":"Crew","on":true,"core":false,"needs":["scout"],
      "uses":[],"needed_by":[],"summary":""}],"problems":[],"dry_run":false,"actions":[
      {"what":"note","ok":true,"message":"also turning on scout (crew needs it)"},
      {"what":"beagle crew watch install","ok":false,"message":"launchctl failed"},
      {"what":"crew on","ok":true,"message":"crew is on"}]}
      """
    let change = try BeagleAPI.decoder.decode(FeatureChange.self, from: Data(json.utf8))
    #expect(change.notes == ["also turning on scout (crew needs it)"])
    #expect(change.steps.map(\.what) == ["beagle crew watch install"])
    #expect(change.failed.map(\.message) == ["launchctl failed"])
  }

  @Test func aRefusalKeepsTheMacsWords() async throws {
    stub.route { _ in .init(status: 409, body: fixture("error-feature-needed")) }
    let message = "crew needs scout — turn crew off first: beagle features off crew scout"
    await #expect(
      throws: APIError.server(status: 409, code: "feature_needed", message: message)
    ) { try await stub.api().setFeature("scout", on: false) }
  }

  @Test func anOffToolsRouteSaysSo() async throws {
    stub.route { _ in .init(status: 404, body: fixture("error-feature-off")) }
    do {
      let _: [String: String] = try await stub.api().get(["v1", "rca"])
      Issue.record("expected feature_off")
    } catch let error as APIError {
      let message = try #require(error.featureOff)
      #expect(message.hasPrefix("RCA is turned off on this Mac"))
      #expect(error.errorDescription == message)
    }
    #expect(APIError.server(status: 404, code: "not_found", message: "x").featureOff == nil)
  }
}
