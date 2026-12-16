import BeaglePairing
import BeaglePush
import BeagleUI
import UIKit
import UserNotifications

/// What lives as long as the app: the pairing, push notifications, which tools are on (the
/// features store), and links waiting to open.
///
/// It is the app delegate because APNs hands the device token to one, and the notification
/// center's delegate (taps, foreground banners) must be set before launch finishes.
final class AppDelegate: NSObject, UIApplicationDelegate, UNUserNotificationCenterDelegate {
  let pairing: Pairing
  let push: Push
  let features: FeatureStore
  let links = OpenedLinks()

  override init() {
    let setup = Self.setup()
    pairing = setup.pairing
    push = Push(
      pairing: setup.pairing, secrets: setup.secrets, authorizer: setup.authorizer,
      environment: Self.apnsEnvironment, topic: Bundle.main.bundleIdentifier ?? "",
      name: UIDevice.current.name)
    features = FeatureStore(pairing: setup.pairing, defaults: setup.defaults)
    super.init()
    #if DEBUG
      (setup.authorizer as? DemoPushAuthorizer)?.push = push
    #endif
  }

  /// The APNs host this build's tokens belong to: Xcode (Debug) installs use the sandbox,
  /// TestFlight and App Store builds production.
  static var apnsEnvironment: String {
    #if DEBUG
      "development"
    #else
      "production"
    #endif
  }

  /// The Keychain service the token and install id are filed under.
  ///
  /// Keep it unchanged, so an existing pairing survives updates.
  static let keychainService = "dev.beagletools.beagle"

  /// The pairing, where secrets live, who asks iOS for push, and the defaults the features store
  /// caches in.
  ///
  /// UI tests launch with `-ui-testing` (a throwaway Keychain service and defaults suite, so they
  /// never see or change a real pairing) or `-demo-server` (Debug only: paired with the in-app
  /// DemoServer, with a fake push permission and token, and the throwaway defaults suite).
  private static func setup() -> (
    pairing: Pairing, secrets: any SecretStore, authorizer: any PushAuthorizer,
    defaults: UserDefaults
  ) {
    let suite = "dev.beagletools.beagle.uitests"
    #if DEBUG
      if CommandLine.arguments.contains("-demo-server") {
        let pairing = Pairing(
          tool: "scout", preview: DemoServer.links, session: DemoServer.session)
        return (pairing, MemorySecretStore(), DemoPushAuthorizer(), throwaway(suite))
      }
    #endif
    guard CommandLine.arguments.contains("-ui-testing") else {
      let keychain = Keychain(service: keychainService)
      return (
        Pairing(tool: "scout", secrets: keychain), keychain, SystemPushAuthorizer(), .standard
      )
    }
    let defaults = throwaway(suite)
    let keychain = Keychain(service: suite)
    try? keychain.delete(Pairing.legacyTokenAccount)
    let pairing = Pairing(tool: "scout", secrets: keychain, defaults: defaults)
    return (pairing, keychain, SystemPushAuthorizer(), defaults)
  }

  /// The defaults suite `name`, emptied.
  private static func throwaway(_ name: String) -> UserDefaults {
    let defaults = UserDefaults(suiteName: name) ?? .standard
    defaults.removePersistentDomain(forName: name)
    return defaults
  }

  func application(
    _ application: UIApplication,
    didFinishLaunchingWithOptions options: [UIApplication.LaunchOptionsKey: Any]? = nil
  ) -> Bool {
    UNUserNotificationCenter.current().delegate = self
    Task { await push.start() }
    #if DEBUG
      Task { await DemoNotification.postIfAsked() }
    #endif
    return true
  }

  func application(
    _ application: UIApplication, didRegisterForRemoteNotificationsWithDeviceToken token: Data
  ) {
    Task { await push.didRegister(deviceToken: token) }
  }

  func application(
    _ application: UIApplication, didFailToRegisterForRemoteNotificationsWithError error: any Error
  ) {
    push.didFailToRegister(error)
  }

  /// Banners show while the app is open too.
  nonisolated func userNotificationCenter(
    _ center: UNUserNotificationCenter, willPresent notification: UNNotification
  ) async -> UNNotificationPresentationOptions {
    [.banner, .list, .sound]
  }

  /// A tap opens the notification's `beagle.link`, the same way a `beagle://` link does, on the
  /// Mac that sent it (`beagle.machine.id`).
  ///
  /// Main-actor, not `nonisolated`: the async form's generated completion handler runs wherever
  /// this method finishes, and UIKit aborts the app when it runs off the main thread (a tap
  /// from the background crashed straight back to the home screen).
  func userNotificationCenter(
    _ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse
  ) async {
    let beagle = response.notification.request.content.userInfo["beagle"] as? [String: Any]
    guard let link = beagle?["link"] as? String, let url = URL(string: link) else { return }
    let machine = ToolNotification.machine(in: response.notification.request.content.userInfo)
    links.open(url, machine: machine?.id)
  }
}

/// A `beagle://` link waiting for the navigation stack to open it (from a tapped notification).
@Observable
final class OpenedLinks {
  /// The link to open next.
  var pending: URL?
  /// The machine id of the Mac that sent it (`beagle.machine.id`), if it said.
  var machine: String?

  /// Opens `url` as soon as the stack can, on the Mac that is `machine` when given.
  func open(_ url: URL, machine: String? = nil) {
    self.machine = machine
    pending = url
  }
}
