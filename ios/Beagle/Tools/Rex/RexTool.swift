import BeagleAPI
import SwiftUI

/// Rex on the home screen: recent pushes from agents in Rex terminal sessions, and the session
/// screen a notification opens.
enum RexTool {
  static let tool = Tool(
    id: "rex", name: "Rex",
    summary: "Pushes when an agent in a Rex session finishes or needs you",
    systemImage: "terminal",
    screen: { api in AnyView(RexRoot(api: api)) },
    routes: links)

  /// The screens a rex link opens: `sessions/<id>` → that session's events.
  ///
  /// Any other rex link opens the event list, never the pair sheet. The title shows the id until
  /// the events load.
  nonisolated static func links(_ segments: [String]) -> [any Hashable]? {
    guard segments.count == 2, segments[0] == "sessions", !segments[1].isEmpty else { return [] }
    return [RexSessionRoute(id: segments[1])]
  }
}

/// One Rex session's events.
nonisolated struct RexSessionRoute: Hashable {
  let id: String
}

/// Rex's first screen.
///
/// It declares where rex's screens navigate, so the home screen needs no rex-specific routes.
struct RexRoot: View {
  let api: BeagleAPI

  var body: some View {
    RexEventListView(api: api, session: nil)
      .navigationDestination(for: RexSessionRoute.self) { route in
        RexEventListView(api: api, session: route.id)
      }
  }
}
