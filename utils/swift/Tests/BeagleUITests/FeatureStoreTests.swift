import BeagleAPI
import BeaglePairing
import BeagleTestSupport
import Foundation
import Testing

@testable import BeagleUI

/// The features store: what is on, per paired Mac, cached across launches.
@MainActor
struct FeatureStoreTests {
  let stub = StubServer()
  let defaults: UserDefaults

  init() throws {
    let suite = "dev.beagletools.tests.features.\(UUID().uuidString)"
    defaults = try #require(UserDefaults(suiteName: suite))
  }

  func pairing() throws -> Pairing {
    let link = try PairingLink(server: stub.server.absoluteString, token: StubServer.token)
    return Pairing(tool: "scout", preview: link, session: stub.session)
  }

  nonisolated static let list = """
    {"features":[{"id":"rca","name":"RCA","on":false,"core":false,"needs":[],"uses":[],
    "needed_by":[],"summary":"Root-cause write-ups"},{"id":"scout","name":"Scout","on":true,
    "core":false,"needs":[],"uses":[],"needed_by":[],"summary":""}],"problems":[]}
    """

  @Test func everythingIsOnUntilTheMacAnswers() async throws {
    let store = FeatureStore(pairing: try pairing(), defaults: defaults)
    #expect(store.list == nil)
    #expect(store.isOn("rca"))

    stub.route { _ in .init(status: 200, body: Data(Self.list.utf8)) }
    await store.refresh()
    #expect(!store.isOn("rca"))
    #expect(store.isOn("scout"))
    #expect(!store.unreachable)
  }

  @Test func theLastListIsCachedPerMac() async throws {
    let other = try PairingLink(
      server: "https://other.example.ts.net:\(StubServer.port)", token: StubServer.token)
    let link = try PairingLink(server: stub.server.absoluteString, token: StubServer.token)
    let pairing = Pairing(tool: "scout", preview: [link, other], session: stub.session)
    stub.route { _ in .init(status: 200, body: Data(Self.list.utf8)) }
    await FeatureStore(pairing: pairing, defaults: defaults).refresh()

    // The next launch hides RCA before the Mac answers.
    let next = FeatureStore(pairing: pairing, defaults: defaults)
    #expect(!next.isOn("rca"))
    // Another Mac has its own list.
    pairing.select("preview-1")
    #expect(next.list == nil)
    #expect(next.isOn("rca"))
    pairing.select("preview-0")
    #expect(!next.isOn("rca"))
    #expect(FeatureStore.cached(Data("junk".utf8)).isEmpty)
  }

  @Test func theCacheFromBeforeMultiMacIsDropped() throws {
    defaults.set(Data("{}".utf8), forKey: FeatureStore.legacyCacheKey)
    _ = FeatureStore(pairing: try pairing(), defaults: defaults)
    #expect(defaults.data(forKey: FeatureStore.legacyCacheKey) == nil)
  }

  @Test func aFailedRefreshKeepsTheCachedList() async throws {
    let store = FeatureStore(pairing: try pairing(), defaults: defaults)
    stub.route { _ in .init(status: 200, body: Data(Self.list.utf8)) }
    await store.refresh()
    let boom = #"{"error":{"code":"internal","message":"boom"}}"#
    stub.route { _ in .init(status: 500, body: Data(boom.utf8)) }
    await store.refresh()
    #expect(store.error == "The server answered 500: boom")
    #expect(!store.unreachable)
    #expect(!store.isOn("rca"))
  }

  @Test func aMacThatDoesNotAnswerIsUnreachable() async throws {
    let silent = StubServer()  // no routes: every request fails without an HTTP answer
    let link = try PairingLink(server: silent.server.absoluteString, token: StubServer.token)
    let store = FeatureStore(
      pairing: Pairing(tool: "scout", preview: link, session: silent.session), defaults: defaults)
    await store.refresh()
    #expect(store.unreachable)
    #expect(store.error == nil)
    #expect(!FeatureStore.isUnreachable(APIError.unauthorized))
  }

  @Test func aSwitchKeepsTheListTheMacAnswers() async throws {
    let store = FeatureStore(pairing: try pairing(), defaults: defaults)
    let answer = """
      {"features":[{"id":"rca","name":"RCA","on":true,"core":false,"needs":[],"uses":[],
      "needed_by":[],"summary":""}],"problems":[],"dry_run":false,
      "actions":[{"what":"rca on","ok":true,"message":"rca is on"}]}
      """
    stub.route { _ in .init(status: 200, body: Data(answer.utf8)) }
    let change = try await store.turn("rca", on: true)
    #expect(change.actions.count == 1)
    #expect(store.isOn("rca"))
    #expect(store.switching == nil)
  }

  @Test func aRefusalReadsAsTheMacWroteIt() {
    let busy = APIError.server(status: 409, code: "feature_busy", message: "a job is running")
    #expect(FeatureOffView.refusal(busy) == "a job is running")
    #expect(FeatureOffView.refusal(APIError.unauthorized).contains("Pair again"))
  }

  @Test func aRemoteRemembersAToolTurnedOff() {
    var remote = Remote<Int>()
    let message = "RCA is turned off on this Mac"
    remote.apply(.failure(APIError.server(status: 404, code: "feature_off", message: message)))
    #expect(remote.off == message)
    remote.apply(.success(1))
    #expect(remote.off == nil)
    remote.apply(.failure(APIError.server(status: 404, code: "not_found", message: "gone")))
    #expect(remote.off == nil)
  }
}
