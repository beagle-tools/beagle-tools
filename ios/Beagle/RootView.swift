import BeaglePairing
import BeaglePush
import BeagleUI
import SwiftUI

/// The app's one navigation stack: the home screen of tools, each tool's screens, and Settings.
struct RootView: View {
  @Environment(Pairing.self) private var pairing
  @Environment(Push.self) private var push
  @Environment(OpenedLinks.self) private var links
  @Environment(FeatureStore.self) private var features
  @Environment(\.scenePhase) private var phase
  @State private var path = NavigationPath()
  /// A `beagle://pair?…` link that opened the app, waiting for confirmation.
  @State private var openedLink: OpenedLink?
  /// The home screen's server mode, whose extend sheet a `beagle://server-mode/extend` link opens.
  @State private var serverMode = ServerModeStatus()
  /// A tool whose link opened while it is off on the Mac: home says so.
  @State private var offNotice: String?

  struct OpenedLink: Identifiable {
    let id = UUID()
    let text: String
  }

  var body: some View {
    NavigationStack(path: $path) {
      HomeView(path: $path, serverMode: serverMode, offNotice: $offNotice)
        .navigationDestination(for: HomeRoute.self) { route in
          switch route {
          case .settings:
            SettingsView()
          case .notifications:
            NotificationsView()
          case .features:
            FeaturesView()
          case .mac(let id):
            MacDetailView(id: id)
          case .tool(let id):
            toolScreen(id)
          }
        }
    }
    // A new pairing or another Mac drops screens deeper than a tool's first one, which showed the
    // old one.
    // Settings (always alone on the stack) and a tool's first screen stay; the latter reloads.
    .onChange(of: pairing.current) {
      if path.count > 1 { path = NavigationPath() }
    }
    // A tool's link (a tapped notification, or `beagle://scout/projects/…`) opens its screen;
    // `beagle://server-mode/extend` opens home with server mode's extend sheet, and a link from
    // a tool with no screen for it yet (`beagle://sandbox/<id>`) opens home.
    // Anything else is a pairing link: scanning the QR code with the iPhone Camera app opens it
    // here, and pairing still waits for a tap on Pair, so a stray link can't repoint the app.
    .onOpenURL(perform: open)
    .onChange(of: links.pending, initial: true) {
      guard let url = links.pending else { return }
      let machine = links.machine
      links.pending = nil
      links.machine = nil
      // A push from another paired Mac: show that Mac, then open its link once the switch (which
      // empties the stack) and its tool list are in.
      if let machine, let mac = pairing.mac(machine: machine), mac.id != pairing.selectedID {
        pairing.select(mac.id)
        Task {
          await features.refresh()
          route(url)
        }
      } else {
        open(url)
      }
    }
    // Which machine each Mac is, once per launch (fills in Macs paired before serve said so).
    .task { await pairing.refreshMachines() }
    // Registers this phone for push with every paired Mac, again after any pairing changes.
    .task(id: pairing.macs) { await push.sync() }
    // Which tools are on: at launch, on switching Macs, and whenever the app comes to the front.
    .task(id: RefreshKey(link: pairing.current, active: phase == .active)) {
      guard phase == .active else { return }
      // A token the Keychain couldn't give at launch (before the first unlock) is readable now.
      pairing.reloadTokens()
      await features.refresh()
    }
    .sheet(item: $openedLink) { opened in
      PairView(initialLink: opened.text)
    }
  }

  private func open(_ url: URL) {
    guard url.scheme?.lowercased() == "beagle" else { return }
    // A tool's link before the Mac has said which tools are on (a notification tapped at
    // launch): ask first, so an off tool's link goes home instead of to a dead screen.
    if features.list == nil, pairing.current != nil, Tools.offTool(url, isOn: { _ in false }) != nil
    {
      Task {
        await features.refresh()
        route(url)
      }
    } else {
      route(url)
    }
  }

  private func route(_ url: URL) {
    if let id = Tools.offTool(url, isOn: features.isOn) {
      // A link (an old notification) for a tool turned off on the Mac: home says it is off.
      openedLink = nil
      path = NavigationPath()
      offNotice = id
    } else if HomeView.opensExtendSheet(url) {
      // Server mode lives on the home screen, so go home and open its sheet (once paired).
      openedLink = nil
      path = NavigationPath()
      serverMode.extendShown = pairing.current != nil
    } else if let toolPath = Tools.path(for: url) {
      openedLink = nil
      path = toolPath
    } else if Tools.opensHome(url) {
      // A push from a tool in a link shape its screens don't know.
      openedLink = nil
      path = NavigationPath()
    } else {
      openedLink = OpenedLink(text: url.absoluteString)
    }
  }

  @ViewBuilder private func toolScreen(_ id: String) -> some View {
    if let tool = Tools.named(id) {
      if pairing.api != nil, !features.isOn(id) {
        FeatureOffView(message: "\(tool.name) is turned off on your Mac.")
          .environment(\.featureID, id)
          .navigationTitle(tool.name)
      } else if let api = pairing.api {
        tool.screen(api).id(pairing.current).environment(\.featureID, id)
      } else {
        ContentUnavailableView {
          Label("Not paired", systemImage: tool.systemImage)
        } description: {
          Text("Pair with `beagle serve` on your Mac to see \(tool.name).")
        } actions: {
          // Settings replaces the stack, so it is never under a tool's screens.
          Button("Open Settings") { path = NavigationPath([HomeRoute.settings]) }
        }
        .navigationTitle(tool.name)
      }
    }
  }
}

/// What restarts the features refresh: another Mac or pairing, or the app coming to the foreground.
private struct RefreshKey: Equatable {
  let link: PairingLink?
  let active: Bool
}

/// Facts about the running build, read from its Info.plist.
enum AppInfo {
  static var version: String {
    let info = Bundle.main.infoDictionary
    let short = info?["CFBundleShortVersionString"] as? String ?? "?"
    let build = info?["CFBundleVersion"] as? String ?? "?"
    return "\(short) (\(build))"
  }
}

#if DEBUG
  #Preview {
    let pairing = Pairing(
      tool: "scout", preview: DemoServer.links, session: DemoServer.session)
    RootView()
      .environment(pairing)
      .environment(DemoPushAuthorizer.push(for: pairing))
      .environment(FeatureStore(pairing: pairing))
      .environment(OpenedLinks())
  }
#endif
