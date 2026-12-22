import BeagleAPI
import BeaglePairing
import BeaglePush
import BeagleTestSupport
import Foundation
import SwiftUI
import Testing

@testable import BeagleUI

/// A secret store whose deletes fail (a locked Keychain).
final class LockedSecrets: SecretStore, @unchecked Sendable {
  let store = MemorySecretStore()
  /// Reads fail too (before the phone's first unlock).
  var readsFail = false
  struct Locked: LocalizedError {
    var errorDescription: String? { "the Keychain is locked" }
  }
  func read(_ account: String) throws -> String? {
    if readsFail { throw Locked() }
    return try store.read(account)
  }
  func write(_ value: String, for account: String) throws { try store.write(value, for: account) }
  func delete(_ account: String) throws { throw Locked() }
}

/// Settings → Macs → one Mac.
@MainActor
struct MacDetailViewTests {
  let stub = StubServer()
  let model = MacDetail()

  func pairing(_ names: [String?] = ["Desk"]) throws -> Pairing {
    let link = try PairingLink(server: stub.server.absoluteString, token: StubServer.token)
    return Pairing(tool: "scout", preview: [link], names: names, session: stub.session)
  }

  func show(_ pairing: Pairing, id: String = "preview-0") -> Screen {
    Screen(NavigationStack { MacDetailView(id: id, model: model) }.environment(pairing))
  }

  @Test func aMacThatAnswersShowsItsVersion() async throws {
    stub.serve(["/v1/version": Data(#"{"beagle":"1.2.3","api":1,"tools":["scout"]}"#.utf8)])
    let pairing = try pairing()
    let screen = show(pairing)
    await screen.settle(until: { screen.shows("settings.connected") })
    #expect(screen.label("settings.connected")?.contains("Connected · beagle 1.2.3") == true)
    #expect(model.name == "Desk")
    #expect(screen.shows("Remove this Mac"))

    stub.route { _ in .init(status: 500, body: ServerModeJSON.boom) }
    await screen.tap("mac.check")
    await screen.settle(until: { model.status == .failed("The server answered 500: boom") })

    model.name = "Studio desk"
    await screen.close()
    #expect(pairing.selected?.name == "Studio desk")
  }

  @Test func pairAgainAndRemoveAskFirst() async throws {
    stub.serve([:])
    let screen = show(try pairing())
    await screen.settle()
    await screen.tap("mac.pairAgain")
    #expect(model.showPair)
    model.showPair = false
    await screen.settle()
    await screen.tap("mac.remove")
    #expect(model.confirmRemove)
    await screen.close()
  }

  @Test func anUnknownMacIsNotPaired() async throws {
    let screen = show(try pairing(), id: "gone")
    await screen.settle()
    #expect(screen.shows("Not paired"))
  }

  @Test func aMacWhoseTokenCantBeReadHasNoAddressYet() async throws {
    let suite = "dev.beagletools.tests.mac.\(UUID().uuidString)"
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    stub.serve([
      "/v1/health": Data(#"{"ok":true}"#.utf8),
      "/v1/version": Data(#"{"beagle":"1.0.0","api":1,"tools":["scout"]}"#.utf8),
    ])
    let secrets = LockedSecrets()
    try await Pairing(tool: "scout", secrets: secrets, defaults: defaults, session: stub.session)
      .pair(try PairingLink(server: stub.server.absoluteString, token: StubServer.token))
    secrets.readsFail = true
    let locked = Pairing(tool: "scout", secrets: secrets, defaults: defaults, session: stub.session)
    let mac = try #require(locked.selected)
    let screen = Screen(NavigationStack { MacDetailView(id: mac.id) }.environment(locked))
    await screen.settle()
    #expect(screen.text.contains("Server"))
    #expect(!screen.shows("settings.connected"))
  }

  @Test func aMacWithoutATokenIsUnknown() async throws {
    let pairing = try pairing()
    let mac = Mac(id: "other", server: stub.server)
    await model.check(mac, in: pairing)
    #expect(model.status == .unknown)
  }

  @Test func removeForgetsThePhoneThenTheMac() async throws {
    let seen = Locked<[String]>([])
    stub.route { request in
      seen.value.append("\(request.httpMethod ?? "") \(request.url?.path() ?? "")")
      return .init(status: 204, body: Data())
    }
    let pairing = try pairing()
    let push = Push(
      pairing: pairing, secrets: MemorySecretStore(), authorizer: GrantedAuthorizer(),
      environment: "development", topic: "dev.beagletools.beagle", name: "iPhone")
    let mac = try #require(pairing.selected)
    #expect(await model.remove(mac, from: pairing, push: push))
    #expect(seen.value == ["DELETE /v1/devices/\(push.deviceID)"])
    #expect(pairing.macs.isEmpty)
    #expect(model.problem == nil)
  }

  @Test func aFailedRemoveSaysWhyAndKeepsTheMac() async throws {
    let suite = "dev.beagletools.tests.mac.\(UUID().uuidString)"
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    stub.serve([
      "/v1/health": Data(#"{"ok":true}"#.utf8),
      "/v1/version": Data(#"{"beagle":"1.0.0","api":1,"tools":["scout"]}"#.utf8),
    ])
    let pairing = Pairing(
      tool: "scout", secrets: LockedSecrets(), defaults: defaults, session: stub.session)
    try await pairing.pair(
      try PairingLink(server: stub.server.absoluteString, token: StubServer.token))
    let mac = try #require(pairing.selected)
    #expect(!(await model.remove(mac, from: pairing, push: nil)))
    #expect(model.problem == "the Keychain is locked")
    #expect(pairing.macs.count == 1)

    let screen = Screen(MacDetailView(id: mac.id, model: model).environment(pairing))
    await screen.settle()
    #expect(screen.label("mac.problem") == "the Keychain is locked")
  }
}
