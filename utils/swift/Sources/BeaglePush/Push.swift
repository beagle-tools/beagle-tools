import BeagleAPI
import BeaglePairing
import Foundation
import Observation

/// This phone's push notifications: permission, the APNs token, its registration with every paired
/// Mac, and its per-tool settings on each (docs/serve-push.md, "The app"; docs/multi-mac.md).
///
/// Nothing here blocks the app: a failure shows on the Notifications screen and is retried on the
/// next launch or pairing.
@MainActor
@Observable
public final class Push {
  /// Where registration with a Mac stands.
  public enum State: Equatable, Sendable {
    /// Not paired, or notifications not allowed: nothing to register.
    case idle
    /// Allowed, waiting for APNs to hand over a token.
    case waitingForToken
    /// Sending the token to the Mac.
    case registering
    /// Registered; the Mac's settings and catalog for this phone.
    case registered(NotificationDocument)
    /// Registering failed; why, for the person holding the phone.
    case failed(String)
  }

  /// Whether this app may show notifications.
  public private(set) var permission: PushPermission = .notDetermined
  /// Where registration stands with each paired Mac, by Mac id.
  public private(set) var states: [String: State] = [:]
  /// Where registration stands with the selected Mac (the one the Notifications screen shows).
  public var state: State { pairing.selectedID.flatMap { states[$0] } ?? .idle }
  /// The last failed settings change or test push, if any.
  public private(set) var problem: String?

  /// The id this install registers as (``InstallID``).
  public let deviceID: String

  @ObservationIgnored private let pairing: Pairing
  @ObservationIgnored private let authorizer: any PushAuthorizer
  @ObservationIgnored private let environment: String
  @ObservationIgnored private let topic: String
  @ObservationIgnored private let name: String
  @ObservationIgnored private var token: String?

  /// Push for the Macs in `pairing`. `environment` is `development` or `production` (the
  /// APNs host this build's tokens belong to), `topic` the bundle ID, `name` the phone's name.
  public init(
    pairing: Pairing, secrets: any SecretStore, authorizer: any PushAuthorizer,
    environment: String, topic: String, name: String
  ) {
    self.pairing = pairing
    self.authorizer = authorizer
    self.environment = environment
    self.topic = topic
    self.name = String(name.prefix(64))
    deviceID = InstallID.load(from: secrets)
  }

  /// On launch: reads the permission and, when allowed, asks APNs for a token.
  ///
  /// Never prompts.
  public func start() async {
    permission = await authorizer.permission()
    if permission == .authorized { authorizer.registerForRemoteNotifications() }
  }

  /// Shows the system prompt (from "Turn on notifications"), then registers when granted.
  public func requestPermission() async {
    do {
      _ = try await authorizer.requestPermission()
    } catch {
      problem = error.localizedDescription
    }
    await start()
  }

  /// APNs answered with this phone's token: send it to the Mac.
  public func didRegister(deviceToken: Data) async {
    token = deviceToken.hexString
    await sync()
  }

  /// APNs refused to give a token (for example, no Push capability in this build's profile).
  public func didFailToRegister(_ error: any Error) {
    let failed = State.failed(
      "This phone couldn't get a push token: \(error.localizedDescription)")
    states = Dictionary(uniqueKeysWithValues: pairing.macs.map { ($0.id, failed) })
  }

  /// Registers the token with every paired Mac (on launch, a new token, or a new pairing), and
  /// forgets the state of Macs no longer paired.
  public func sync() async {
    states = states.filter { id, _ in pairing.macs.contains { $0.id == id } }
    await withTaskGroup(of: Void.self) { group in
      for mac in pairing.macs { group.addTask { await self.sync(mac) } }
    }
  }

  /// Registers the token with Mac `mac`.
  public func sync(_ mac: Mac) async {
    guard permission == .authorized, let api = pairing.api(for: mac) else {
      states[mac.id] = .idle
      return
    }
    guard let token else {
      states[mac.id] = .waitingForToken
      return
    }
    states[mac.id] = .registering
    // An older `beagle serve` (no `machine`) refuses fields it doesn't know.
    let registration = DeviceRegistration(
      apnsToken: token, environment: environment, topic: topic, name: name,
      macLabel: mac.machine == nil ? nil : mac.name)
    do {
      states[mac.id] = .registered(try await api.registerDevice(deviceID, registration))
    } catch {
      states[mac.id] = .failed(error.localizedDescription)
    }
  }

  /// Reloads this phone's settings from the selected Mac (when the Notifications screen opens).
  ///
  /// A Mac that forgot this phone (`pair --rotate`) gets it registered again.
  public func refresh() async {
    guard case .registered = state, let mac = pairing.selected, let api = pairing.api(for: mac)
    else { return }
    do {
      states[mac.id] = .registered(try await api.notificationSettings(deviceID))
    } catch APIError.server(status: 404, _, _) {
      await sync(mac)
    } catch {
      states[mac.id] = .failed(error.localizedDescription)
    }
  }

  /// Turns a tool's notifications on or off as a whole.
  public func setEnabled(_ on: Bool, for tool: NotificationToolInfo) async {
    await change(tool) { $0.enabled = on }
  }

  /// Turns one of a tool's events on or off.
  public func setEvent(_ kind: String, _ on: Bool, for tool: NotificationToolInfo) async {
    await change(tool) { $0.events[kind] = on }
  }

  /// Saves a change to a tool's settings on the selected Mac right away; the screen shows what
  /// the Mac saved.
  private func change(
    _ tool: NotificationToolInfo, _ edit: (inout ToolNotificationSettings) -> Void
  ) async {
    guard case .registered(var document) = state, let mac = pairing.selected,
      let api = pairing.api(for: mac)
    else { return }
    var settings = document.settings(for: tool)
    edit(&settings)
    document.settings[tool.tool] = settings
    states[mac.id] = .registered(document)
    do {
      states[mac.id] = .registered(
        try await api.saveNotificationSettings(deviceID, document.settings))
      problem = nil
    } catch {
      problem = "Not saved: \(error.localizedDescription)"
      await sync(mac)
    }
  }

  /// Asks the selected Mac to push a test notification now; answers what happened, in words.
  public func sendTest() async -> String {
    guard let api = pairing.api else { return "Pair with your Mac first." }
    do {
      return try await api.sendTestPush(deviceID).message
    } catch {
      return error.localizedDescription
    }
  }

  /// Before removing Mac `mac` (the selected one when nil): it forgets this phone, so it stops
  /// pushing to it.
  ///
  /// Best effort.
  public func forget(_ mac: Mac? = nil) async {
    guard let mac = mac ?? pairing.selected else { return }
    if let api = pairing.api(for: mac) { try? await api.forgetDevice(deviceID) }
    states[mac.id] = nil
  }
}
