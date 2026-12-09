import BeagleAPI
import SwiftUI

/// Rex on the home screen: where each Rex terminal session stands (done, or needs you), and the
/// list a notification opens with its session highlighted.
enum RexTool {
  static let tool = Tool(
    id: ToolIcon.rex.id, name: ToolIcon.rex.name,
    summary: "Rex sessions whose agent is done or needs you; tap one to open it in Rex",
    systemImage: ToolIcon.rex.systemImage,
    screen: { api in AnyView(RexRoot(api: api)) },
    routes: links)

  /// The screens a rex link opens: `sessions/<id>` → the session list with that session
  /// highlighted.
  ///
  /// Any other rex link opens the session list, never the pair sheet.
  nonisolated static func links(_ segments: [String]) -> [any Hashable]? {
    guard segments.count == 2, segments[0] == "sessions", !segments[1].isEmpty else { return [] }
    return [RexSessionRoute(id: segments[1])]
  }
}

/// The session list, with one session highlighted.
nonisolated struct RexSessionRoute: Hashable {
  let id: String
}

/// Rex's first screen.
///
/// It declares where rex's screens navigate, so the home screen needs no rex-specific routes.
struct RexRoot: View {
  let api: BeagleAPI

  var body: some View {
    RexSessionListView(api: api, highlight: nil)
      .navigationDestination(for: RexSessionRoute.self) { route in
        RexSessionListView(api: api, highlight: route.id)
      }
  }
}
