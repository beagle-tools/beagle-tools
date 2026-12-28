import BeagleAPI
import BeaglePairing
import BeaglePush
import BeagleTestSupport
import Foundation
import SwiftUI
import Testing

@testable import BeagleUI

/// A permission the test sets, and a prompt that grants it.
@MainActor
final class SettableAuthorizer: PushAuthorizer {
  var current: PushPermission
  init(_ current: PushPermission) { self.current = current }
  func permission() async -> PushPermission { current }
  func requestPermission() async throws -> Bool {
    current = .authorized
    return true
  }
  func registerForRemoteNotifications() {}
}

/// The Notifications part of Settings, at each step from asking to registered.
@MainActor
struct NotificationsScreenTests {
  let stub = StubServer()
  let seen = Locked<[String]>([])

  /// Scout's catalog with no saved settings for `task_done` (so its default shows).
  static let document = Data(
    """
    {"settings":{"scout":{"enabled":true,"events":{"blocked":true}}},"catalog":[{"tool":"scout",
    "name":"Scout","events":[
    {"kind":"blocked","label":"A task is blocked (needs you)","default":true,"sound":true},
    {"kind":"task_done","label":"Every finished task","default":false,"sound":false}]}]}
    """.utf8)

  func push(_ permission: PushPermission, answer: StubServer.Reply? = nil) throws -> Push {
    let reply = answer ?? .init(status: 200, body: Self.document)
    stub.route { [seen] request in
      seen.value.append("\(request.httpMethod ?? "") \(request.url?.path() ?? "")")
      if request.url?.path().hasSuffix("/test") == true {
        return .init(status: 200, body: Data(#"{"delivered":true,"message":"Sent."}"#.utf8))
      }
      return reply
    }
    let link = try PairingLink(server: stub.server.absoluteString, token: StubServer.token)
    return Push(
      pairing: Pairing(tool: "scout", preview: link, session: stub.session),
      secrets: MemorySecretStore(), authorizer: SettableAuthorizer(permission),
      environment: "development", topic: "dev.beagletools.beagle", name: "iPhone")
  }

  func show(_ push: Push, opened: Locked<[URL]> = Locked([])) -> Screen {
    Screen(
      Form { NotificationSettingsSection() }
        .environment(push)
        .environment(
          \.openURL,
          OpenURLAction { url in
            opened.value.append(url)
            return .handled
          }))
  }

  @Test func turnOnAsksForPermission() async throws {
    let push = try push(.notDetermined)
    await push.start()
    let screen = show(push)
    await screen.settle()
    await screen.tap("notifications.turnOn")
    await screen.settle(until: { push.permission == .authorized })
    #expect(screen.shows("Pair with your Mac to get notifications."))
  }

  @Test func deniedSendsYouToIOSSettings() async throws {
    let push = try push(.denied)
    await push.start()
    let opened = Locked<[URL]>([])
    let screen = show(push, opened: opened)
    await screen.settle()
    #expect(screen.shows("Notifications are off for Beagle in iOS Settings."))
    await screen.tap("notifications.openSettings")
    await screen.settle(until: { opened.value.count == 1 })
  }

  @Test func allowedButUnpairedSaysToPair() async throws {
    let push = try push(.authorized)
    await push.start()
    await push.sync()
    let screen = show(push)
    await screen.settle()
    #expect(push.state == .waitingForToken)
  }

  @Test func aFailedRegistrationOffersARetry() async throws {
    let push = try push(.authorized, answer: .init(status: 500, body: ServerModeJSON.boom))
    await push.start()
    await push.didRegister(deviceToken: Data([1]))
    let screen = show(push)
    await screen.settle()
    #expect(screen.text.contains("The server answered 500: boom"))
    let before = seen.value.count
    await screen.tap("notifications.retry")
    await screen.settle(until: { seen.value.count > before })
  }

  @Test func registeredShowsEachToolsSwitchesAndSendsATest() async throws {
    let push = try push(.authorized)
    await push.start()
    await push.didRegister(deviceToken: Data([1]))
    let screen = show(push)
    await screen.settle(until: { screen.shows("notifications.registered") })
    #expect(screen.shows("Every finished task"))

    await screen.tap("notifications.test")
    await screen.settle(until: { screen.label("notifications.testResult") == "Sent." })

    await screen.tap("notifications.scout.task_done")
    await screen.settle(until: {
      seen.value.last == "PUT /v1/devices/\(push.deviceID)/notifications"
    })
    let saves = seen.value.count
    await screen.tap("notifications.scout.enabled")
    await screen.settle(until: { seen.value.count > saves })
  }

  @Test func aProblemShowsUnderTheSwitches() async throws {
    let push = try push(.authorized)
    await push.start()
    await push.didRegister(deviceToken: Data([1]))
    guard case .registered(let doc) = push.state, let scout = doc.catalog.first else {
      Issue.record("not registered: \(push.state)")
      return
    }
    stub.route { _ in .init(status: 500, body: ServerModeJSON.boom) }
    await push.setEnabled(false, for: scout)
    let screen = show(push)
    await screen.settle()
    #expect(screen.label("notifications.problem") == "Not saved: The server answered 500: boom")
  }
}
