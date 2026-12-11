import BeagleAPI
import SwiftUI

/// RCA on the home screen: every root-cause analysis by status and severity, and each one's
/// sections, diagrams, tickets and PRs, read-only.
enum RcaTool {
  static let tool = Tool(
    id: ToolIcon.rca.id, name: ToolIcon.rca.name,
    summary: "Root-cause analysis workspaces: what broke, why, and how to fix it",
    systemImage: ToolIcon.rca.systemImage,
    screen: { api in AnyView(RcaRoot(api: api)) },
    routes: links)

  /// The screens an RCA link opens past the list: `<id>` (a push's `beagle://rca/<id>`) → that
  /// RCA.
  ///
  /// Any other RCA link opens the list, never the pair sheet.
  nonisolated static func links(_ segments: [String]) -> [any Hashable]? {
    guard segments.count == 1, let id = segments.first, !id.isEmpty else { return [] }
    return [RcaRoute(id: id)]
  }
}

/// RCA's first screen.
///
/// It declares where RCA's screens navigate, so the home screen needs no RCA routes.
struct RcaRoot: View {
  let api: BeagleAPI

  var body: some View {
    RcaListView(api: api)
      .navigationDestination(for: RcaRoute.self) { route in
        RcaView(api: api, route: route)
      }
      .navigationDestination(for: RcaSectionRoute.self) { route in
        RcaSectionView(api: api, route: route)
      }
  }
}
