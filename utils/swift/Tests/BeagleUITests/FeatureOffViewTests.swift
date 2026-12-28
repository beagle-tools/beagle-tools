import BeagleAPI
import BeaglePairing
import BeagleTestSupport
import Foundation
import SwiftUI
import Testing

@testable import BeagleUI

/// A tool's screen when the tool is off on the Mac, and switching it back on from there.
@MainActor
struct FeatureOffViewTests {
  let stub = StubServer()
  let defaults: UserDefaults

  init() throws {
    defaults = try #require(UserDefaults(suiteName: "dev.beagletools.tests.off.\(UUID())"))
  }

  func store(paired: Bool = true) throws -> FeatureStore {
    let link = try PairingLink(server: stub.server.absoluteString, token: StubServer.token)
    let pairing = Pairing(tool: "rca", preview: link, session: stub.session)
    if !paired { try pairing.unpair() }
    return FeatureStore(pairing: pairing, defaults: defaults)
  }

  /// Answers the list with rca off, and a switch with `switchReply`.
  func serve(switchReply: StubServer.Reply) {
    stub.route { request in
      if request.httpMethod == "PUT" { return switchReply }
      return .init(status: 200, body: Data(FeatureStoreTests.list.utf8))
    }
  }

  nonisolated static let turnedOn = StubServer.Reply(
    status: 200,
    body: Data(
      """
      {"features":[{"id":"rca","name":"RCA","on":true,"core":false,"needs":[],"uses":[],
      "needed_by":[],"summary":""}],"problems":[],"dry_run":false,
      "actions":[{"what":"rca on","ok":true,"message":"rca is on"}]}
      """.utf8))

  @Test func turnOnSwitchesTheToolAndReloadsTheScreen() async throws {
    serve(switchReply: Self.turnedOn)
    let store = try store()
    let reloads = Calls()
    let screen = Screen(
      FeatureOffView(message: "RCA is off on this Mac", turnedOn: { reloads.call() })
        .environment(store)
        .environment(\.featureID, "rca"))
    await screen.settle(until: { store.list != nil })
    #expect(screen.label("featureOff.message") == "RCA is off on this Mac")
    await screen.tap("featureOff.turnOn")
    await screen.settle(until: { reloads.count == 1 })
    #expect(store.isOn("rca"))
    #expect(!screen.shows("featureOff.problem"))
  }

  @Test func aRefusalShowsTheMacsWords() async throws {
    serve(
      switchReply: .init(
        status: 409,
        body: Data(#"{"error":{"code":"feature_needed","message":"crew needs it"}}"#.utf8)))
    let store = try store()
    let screen = Screen(
      FeatureOffView(message: "RCA is off").environment(store).environment(\.featureID, "rca"))
    await screen.settle()
    await screen.tap("featureOff.turnOn")
    await screen.settle(until: { screen.label("featureOff.problem") == "crew needs it" })
  }

  @Test func withoutAStoreOrToolThereIsNoButton() async {
    let screen = Screen(FeatureOffView(message: "RCA is off"))
    await screen.settle()
    #expect(screen.shows("featureOff.message"))
    #expect(!screen.shows("featureOff.turnOn"))
  }

  @Test func aDryRunSaysWhatTurningOffWouldDo() async throws {
    let seen = Locked<String?>(nil)
    stub.route { request in
      seen.value = String(data: body(of: request), encoding: .utf8)
      return Self.turnedOn
    }
    let change = try await store().dryRun(off: "rca")
    #expect(change.actions.first?.message == "rca is on")
    #expect(seen.value?.contains(#""dry_run":true"#) == true)
    #expect(seen.value?.contains(#""on":false"#) == true)
  }

  @Test func switchingBeforePairingAsksToPair() async throws {
    let store = try store(paired: false)
    await #expect(throws: FeatureStore.NotPaired.self) { try await store.turn("rca", on: true) }
    #expect(FeatureStore.NotPaired().localizedDescription.contains("beagle serve"))
    await store.refresh()
    #expect(store.list == nil)
  }

  @Test func aCancelledRefreshChangesNothing() async throws {
    serve(switchReply: Self.turnedOn)
    let store = try store()
    let refresh = Task { await store.refresh() }
    refresh.cancel()
    await refresh.value
    #expect(store.list == nil)
    #expect(store.error == nil)
    #expect(!store.unreachable)
  }
}

/// A value shared with a stub route (which runs on URLProtocol's threads).
final class Locked<Value: Sendable>: @unchecked Sendable {
  private let lock = NSLock()
  private var stored: Value
  init(_ value: Value) { stored = value }
  var value: Value {
    get { lock.withLock { stored } }
    set { lock.withLock { stored = newValue } }
  }
}

/// A request's body: URLProtocol sees it as a stream, never `httpBody`.
func body(of request: URLRequest) -> Data {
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
