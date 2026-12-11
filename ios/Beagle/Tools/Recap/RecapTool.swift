import BeagleAPI
import SwiftUI

/// Recap on the home screen: every PR recap, and each one's write-up, diagrams, diff and comment
/// threads with their agent reviews, read-only.
enum RecapTool {
  static let tool = Tool(
    id: ToolIcon.recap.id, name: ToolIcon.recap.name,
    summary: "PR recaps: the diff plus a plain-language write-up of what it fixes and why",
    systemImage: ToolIcon.recap.systemImage,
    screen: { api in AnyView(RecapRoot(api: api)) },
    routes: links)

  /// The screens a recap link opens past the list: `<id>` (a push's `beagle://recap/<id>`) →
  /// that recap.
  ///
  /// Any other recap link opens the list, never the pair sheet.
  nonisolated static func links(_ segments: [String]) -> [any Hashable]? {
    guard segments.count == 1, let id = segments.first, !id.isEmpty else { return [] }
    return [RecapRoute(id: id)]
  }
}

/// Recap's first screen.
///
/// It declares where recap's screens navigate, so the home screen needs no recap routes.
struct RecapRoot: View {
  let api: BeagleAPI

  var body: some View {
    RecapListView(api: api)
      .navigationDestination(for: RecapRoute.self) { route in
        RecapView(api: api, route: route)
      }
  }
}
