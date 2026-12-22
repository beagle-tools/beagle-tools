import BeagleAPI
import BeaglePairing
import BeagleTestSupport
import Foundation
import Testing
import UserNotifications

@testable import BeaglePush

/// A permission prompt that fails outright.
struct PromptFailed: LocalizedError {
  var errorDescription: String? { "the prompt failed" }
}

/// Push when something goes wrong: a failed prompt, no token, a Mac that forgot this phone, a
/// setting the Mac won't save.
@MainActor
struct PushFailureTests {
  let stub = StubServer()
  let seen = Seen()
  let authorizer = FakeAuthorizer()

  /// A Push paired with the stub, whose answers `route` decides (after recording each request).
  func makePush(_ route: @escaping @Sendable (URLRequest) -> StubServer.Reply) throws -> Push {
    stub.route { [seen] request in
      seen.add(request)
      return route(request)
    }
    let link = try PairingLink(server: stub.server.absoluteString, token: StubServer.token)
    return Push(
      pairing: Pairing(tool: "scout", preview: link, session: stub.session),
      secrets: MemorySecretStore(), authorizer: authorizer,
      environment: "development", topic: "dev.beagletools.beagle", name: "iPhone")
  }

  nonisolated static let ok: @Sendable (URLRequest) -> StubServer.Reply = { _ in
    .init(status: 200, body: document)
  }

  nonisolated static func error(_ status: Int, _ code: String) -> StubServer.Reply {
    .init(status: status, body: Data(#"{"error":{"code":"\#(code)","message":"\#(code)"}}"#.utf8))
  }

  /// Registered with the stub: allowed, with a token.
  func registered(_ push: Push) async {
    authorizer.current = .authorized
    await push.start()
    await push.didRegister(deviceToken: Data([1, 2, 3]))
  }

  @Test func aFailedPromptShowsWhyAndStillReadsThePermission() async throws {
    final class Failing: PushAuthorizer {
      func permission() async -> PushPermission { .denied }
      func requestPermission() async throws -> Bool { throw PromptFailed() }
      func registerForRemoteNotifications() {}
    }
    let link = try PairingLink(server: stub.server.absoluteString, token: StubServer.token)
    let push = Push(
      pairing: Pairing(tool: "scout", preview: link, session: stub.session),
      secrets: MemorySecretStore(), authorizer: Failing(),
      environment: "development", topic: "dev.beagletools.beagle", name: "iPhone")
    await push.requestPermission()
    #expect(push.problem == "the prompt failed")
    #expect(push.permission == .denied)
  }

  @Test func noPermissionMeansNothingToRegister() async throws {
    let push = try makePush(Self.ok)
    await push.sync()
    #expect(push.state == .idle)
    #expect(seen.requests.isEmpty)
  }

  @Test func aRefusedTokenFailsEveryMac() async throws {
    let push = try makePush(Self.ok)
    push.didFailToRegister(PromptFailed())
    #expect(push.state == .failed("This phone couldn't get a push token: the prompt failed"))
  }

  @Test func aMacThatForgotThisPhoneGetsItAgain() async throws {
    let forgot = Locked(false)
    let push = try makePush { request in
      if request.url?.path().hasSuffix("/notifications") == true, forgot.value {
        return Self.error(404, "not_found")
      }
      return .init(status: 200, body: document)
    }
    await registered(push)
    forgot.value = true
    await push.refresh()
    #expect(
      seen.requests.suffix(2) == [
        "GET /v1/devices/\(push.deviceID)/notifications", "PUT /v1/devices/\(push.deviceID)",
      ])
    guard case .registered = push.state else {
      Issue.record("not registered again: \(push.state)")
      return
    }
  }

  @Test func aRefreshThatFailsOtherwiseSaysWhy() async throws {
    let broken = Locked(false)
    let push = try makePush { _ in
      broken.value ? Self.error(500, "boom") : .init(status: 200, body: document)
    }
    await registered(push)
    broken.value = true
    await push.refresh()
    #expect(push.state == .failed("The server answered 500: boom"))
  }

  @Test func refreshDoesNothingUntilRegistered() async throws {
    let push = try makePush(Self.ok)
    await push.refresh()
    #expect(seen.requests.isEmpty)
  }

  @Test func theMasterSwitchSavesAndAFailedSaveSaysSoAndRegistersAgain() async throws {
    let refuse = Locked(false)
    let push = try makePush { request in
      if request.httpMethod == "PUT", request.url?.path().hasSuffix("/notifications") == true,
        refuse.value
      {
        return Self.error(500, "disk full")
      }
      return .init(status: 200, body: document)
    }
    await registered(push)
    guard case .registered(let doc) = push.state, let scout = doc.catalog.first else {
      Issue.record("not registered: \(push.state)")
      return
    }
    await push.setEnabled(false, for: scout)
    let sent = try JSONDecoder().decode(
      [String: ToolNotificationSettings].self, from: seen.lastBody)
    #expect(sent["scout"]?.enabled == false)
    #expect(push.problem == nil)

    refuse.value = true
    await push.setEnabled(true, for: scout)
    #expect(push.problem == "Not saved: The server answered 500: disk full")
    #expect(seen.requests.last == "PUT /v1/devices/\(push.deviceID)")
  }

  @Test func aChangeBeforeRegisteringSendsNothing() async throws {
    let push = try makePush(Self.ok)
    let doc = try BeagleAPI.plainDecoder.decode(NotificationDocument.self, from: document)
    await push.setEnabled(false, for: try #require(doc.catalog.first))
    #expect(seen.requests.isEmpty)
  }

  @Test func aTestPushReportsWhatTheMacSaid() async throws {
    let push = try makePush { _ in
      .init(status: 200, body: Data(#"{"delivered":true,"message":"sent"}"#.utf8))
    }
    #expect(await push.sendTest() == "sent")
  }

  @Test func aTestPushBeforePairingAsksToPair() async throws {
    let link = try PairingLink(server: stub.server.absoluteString, token: StubServer.token)
    let pairing = Pairing(tool: "scout", preview: link, session: stub.session)
    try pairing.unpair()
    let push = Push(
      pairing: pairing, secrets: MemorySecretStore(), authorizer: authorizer,
      environment: "development", topic: "dev.beagletools.beagle", name: "iPhone")
    #expect(await push.sendTest() == "Pair with your Mac first.")
    await push.forget()
    #expect(seen.requests.isEmpty)
  }

  @Test(arguments: [
    (UNAuthorizationStatus.authorized, PushPermission.authorized),
    (.provisional, .authorized),
    (.ephemeral, .authorized),
    (.denied, .denied),
    (.notDetermined, .notDetermined),
  ])
  func theSystemsStatusMapsToAPermission(status: UNAuthorizationStatus, want: PushPermission) {
    #expect(PushPermission(status) == want)
  }

  @Test func anUnknownStatusIsNotDetermined() throws {
    let future = try #require(UNAuthorizationStatus(rawValue: 99))
    #expect(PushPermission(future) == .notDetermined)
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
