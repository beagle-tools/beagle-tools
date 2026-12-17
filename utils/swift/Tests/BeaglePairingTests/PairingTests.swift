import BeagleAPI
import BeagleTestSupport
import Foundation
import Testing

@testable import BeaglePairing

/// Pairing against a stubbed server, with an in-memory secret store and a throwaway defaults suite
/// per test.
///
/// (The real Keychain is tested in the app, whose tests are hosted and may use it.)
@MainActor
@Suite(.serialized)
struct PairingTests {
  let stub = StubServer()
  let keychain = MemorySecretStore()
  let suite = "dev.beagletools.beagle.tests.\(UUID().uuidString)"

  // One defaults instance per test, created once: CFPrefs in the simulator
  // has crashed when many suite instances are created and wiped in parallel.
  let defaults: UserDefaults
  let link: PairingLink

  init() throws {
    defaults = try #require(UserDefaults(suiteName: suite))
    link = try PairingLink(server: stub.server.absoluteString, token: StubServer.token)
  }

  func makePairing() -> Pairing {
    Pairing(tool: "scout", secrets: keychain, defaults: defaults, session: stub.session)
  }

  func cleanUp() {
    for key in [Pairing.macsKey, Pairing.selectedKey, Pairing.legacyServerKey] {
      defaults.removeObject(forKey: key)
    }
  }

  /// A `/v1/version` answer from machine `id` (`host` "Studio"), or from an older serve (nil).
  static func version(machine id: String?) -> Data {
    let machine = id.map { #","machine":{"id":"\#($0)","host":"Studio"}"# } ?? ""
    return Data(#"{"beagle":"1.0.0","api":1,"tools":["scout"]\#(machine)}"#.utf8)
  }

  /// Serves health and a version from machine `id`.
  func serveMachine(_ id: String?, on stub: StubServer) {
    stub.serve(["/v1/health": fixture("health"), "/v1/version": Self.version(machine: id)])
  }

  @Test func pairingSavesTheTokenAndSurvivesARestart() async throws {
    defer { cleanUp() }
    stub.serve(["/v1/health": fixture("health"), "/v1/version": fixture("version")])
    let pairing = makePairing()
    #expect(pairing.current == nil)

    let version = try await pairing.pair(link)
    #expect(version.beagle.isEmpty == false)
    #expect(pairing.current == link)
    let mac = try #require(pairing.selected)
    #expect(try keychain.read(mac.tokenAccount) == StubServer.token)
    #expect(mac.server == stub.server)
    // The token never goes to UserDefaults.
    #expect(
      defaults.dictionaryRepresentation().values.contains { "\($0)" == StubServer.token } == false)

    let restarted = makePairing()
    #expect(restarted.current == link)
    #expect(restarted.api?.token == StubServer.token)
  }

  @Test func aRejectedTokenSavesNothing() async {
    defer { cleanUp() }
    stub.route { request in
      request.url?.path() == "/v1/health"
        ? .init(status: 200, body: fixture("health"))
        : .init(status: 401, body: fixture("error-unauthorized"))
    }
    let pairing = makePairing()
    await #expect(throws: APIError.unauthorized) { try await pairing.pair(link) }
    #expect(pairing.current == nil)
    #expect(pairing.macs.isEmpty)
    #expect(defaults.data(forKey: Pairing.macsKey) == nil)
  }

  @Test func aNewerAPIIsRefused() async {
    defer { cleanUp() }
    stub.route { request in
      request.url?.path() == "/v1/health"
        ? .init(status: 200, body: fixture("health"))
        : .init(status: 200, body: Data(#"{"beagle":"9.0.0","api":2,"tools":["scout"]}"#.utf8))
    }
    await #expect(throws: Pairing.Problem.unsupportedAPI(2)) { try await makePairing().pair(link) }
  }

  @Test func unpairForgetsEverything() async throws {
    defer { cleanUp() }
    stub.serve(["/v1/health": fixture("health"), "/v1/version": fixture("version")])
    let pairing = makePairing()
    try await pairing.pair(link)
    let mac = try #require(pairing.selected)
    try pairing.unpair()
    #expect(pairing.current == nil)
    #expect(try keychain.read(mac.tokenAccount) == nil)
    #expect(makePairing().current == nil)
  }

  @Test func aServerWithoutTheToolIsRefused() async {
    defer { cleanUp() }
    stub.route { request in
      request.url?.path() == "/v1/health"
        ? .init(status: 200, body: fixture("health"))
        : .init(status: 200, body: Data(#"{"beagle":"1.0.0","api":1,"tools":["rca"]}"#.utf8))
    }
    await #expect(throws: Pairing.Problem.toolNotServed("scout")) {
      try await makePairing().pair(link)
    }
  }

  @Test func theSamePairingFromBeforeMultiMacMigratesOnce() throws {
    defer { cleanUp() }
    try keychain.write(StubServer.token, for: Pairing.legacyTokenAccount)
    defaults.set(stub.server.absoluteString, forKey: Pairing.legacyServerKey)

    let pairing = makePairing()
    #expect(pairing.current == link)
    #expect(pairing.macs.count == 1)
    #expect(try keychain.read(Pairing.legacyTokenAccount) == nil)
    #expect(defaults.string(forKey: Pairing.legacyServerKey) == nil)
    let restarted = makePairing()
    #expect(restarted.macs == pairing.macs)
    #expect(restarted.current == link)
  }

  @Test func aFailedMigrationKeepsTheOldPairingForNextLaunch() throws {
    defer { cleanUp() }
    let failing = FailingWrites()
    try failing.store.write(StubServer.token, for: Pairing.legacyTokenAccount)
    defaults.set(stub.server.absoluteString, forKey: Pairing.legacyServerKey)
    failing.failWrites = true

    let pairing = Pairing(
      tool: "scout", secrets: failing, defaults: defaults, session: stub.session)
    #expect(pairing.current == link)
    #expect(try failing.read(Pairing.legacyTokenAccount) == StubServer.token)
    #expect(defaults.string(forKey: Pairing.legacyServerKey) == stub.server.absoluteString)
    #expect(defaults.data(forKey: Pairing.macsKey) == nil)
  }

  @Test func repairingTheSameMachineUpdatesItAndKeepsItsName() async throws {
    defer { cleanUp() }
    serveMachine("m-1", on: stub)
    let pairing = makePairing()
    try await pairing.pair(link)
    let mac = try #require(pairing.selected)
    pairing.rename(mac.id, to: "  Desk  ")
    #expect(pairing.selected?.name == "Desk")

    let rotated = try PairingLink(
      server: stub.server.absoluteString, token: String(repeating: "ab", count: 32))
    try await pairing.pair(rotated)
    #expect(pairing.macs.count == 1)
    #expect(pairing.selected?.id == mac.id)
    #expect(pairing.selected?.name == "Desk")
    #expect(pairing.current == rotated)
    #expect(pairing.mac(machine: "m-1")?.id == mac.id)
  }

  @Test func anotherMachineIsAddedSelectedAndSwitchable() async throws {
    defer { cleanUp() }
    let other = StubServer()
    serveMachine("m-1", on: stub)
    serveMachine("m-2", on: other)
    let pairing = makePairing()
    try await pairing.pair(link)
    let second = try PairingLink(server: other.server.absoluteString, token: StubServer.token)
    try await pairing.pair(second)
    #expect(pairing.macs.count == 2)
    #expect(pairing.current == second)

    let first = try #require(pairing.mac(machine: "m-1"))
    pairing.select(first.id)
    #expect(pairing.current == link)
    pairing.select("nope")
    #expect(pairing.current == link)
    #expect(makePairing().current == link)

    try pairing.remove(first.id)
    #expect(pairing.macs.count == 1)
    #expect(pairing.current == second)
    #expect(try keychain.read(first.tokenAccount) == nil)
    #expect(makePairing().macs.map(\.server) == [other.server])
  }

  @Test func refreshMachinesFillsInAMacPairedBeforeServeSaidWhichItIs() async throws {
    defer { cleanUp() }
    serveMachine(nil, on: stub)
    let pairing = makePairing()
    try await pairing.pair(link)
    #expect(pairing.selected?.machine == nil)

    serveMachine("m-1", on: stub)
    await pairing.refreshMachines()
    #expect(pairing.selected?.machine == ServerMachine(id: "m-1", host: "Studio"))
    #expect(makePairing().selected?.machine?.id == "m-1")
  }

  @Test func aBlankNameGoesBackToTheDefaultLabel() async throws {
    defer { cleanUp() }
    serveMachine("m-1", on: stub)
    let pairing = makePairing()
    try await pairing.pair(link)
    let id = try #require(pairing.selectedID)
    pairing.rename(id, to: "Desk")
    pairing.rename(id, to: "   ")
    #expect(pairing.selected?.name == nil)
    #expect(pairing.selected?.label == "Studio")
  }
}

extension PairingTests {
  @Test func aKeychainThatCantBeReadNowNeverDropsAMac() async throws {
    defer { cleanUp() }
    let failing = FailingWrites()
    serveMachine("m-1", on: stub)
    let first = Pairing(tool: "scout", secrets: failing, defaults: defaults, session: stub.session)
    try await first.pair(link)
    let saved = first.macs

    // Locked: the Mac stays listed, without a token, and the launch-time refresh saves nothing.
    failing.failReads = true
    let locked = Pairing(tool: "scout", secrets: failing, defaults: defaults, session: stub.session)
    #expect(locked.macs == saved)
    #expect(locked.current == nil)
    await locked.refreshMachines()
    let stored = try #require(defaults.data(forKey: Pairing.macsKey))
    #expect(try JSONDecoder().decode([Mac].self, from: stored) == saved)

    // Unlocked: the same pairing works again, in this run and the next.
    failing.failReads = false
    locked.reloadTokens()
    #expect(locked.current == link)
    #expect(
      Pairing(tool: "scout", secrets: failing, defaults: defaults, session: stub.session)
        .current == link)
  }

  @Test func aMacWhoseTokenIsGoneIsNoLongerPaired() async throws {
    defer { cleanUp() }
    serveMachine("m-1", on: stub)
    let pairing = makePairing()
    try await pairing.pair(link)
    try keychain.delete(try #require(pairing.selected).tokenAccount)
    #expect(makePairing().macs.isEmpty)
  }
}

/// A store whose reads or writes fail on demand (a locked Keychain, a failed migration).
final class FailingWrites: SecretStore, @unchecked Sendable {
  let store = MemorySecretStore()
  var failWrites = false
  var failReads = false

  struct Refused: Error {}

  func read(_ account: String) throws -> String? {
    if failReads { throw Refused() }
    return try store.read(account)
  }
  func write(_ value: String, for account: String) throws {
    if failWrites { throw Refused() }
    try store.write(value, for: account)
  }
  func delete(_ account: String) throws { try store.delete(account) }
}
