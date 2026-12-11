import BeagleAPI
import SwiftUI

/// Sandbox on the home screen: every `beagle sandbox` run and each run's status, checkpoint, PR
/// stack and recent traffic, read-only.
enum SandboxTool {
  static let tool = Tool(
    id: ToolIcon.sandbox.id, name: ToolIcon.sandbox.name,
    summary: "Watch agents work through a plan in a locked container",
    systemImage: ToolIcon.sandbox.systemImage,
    screen: { api in AnyView(SandboxRoot(api: api)) },
    routes: links)

  /// The screens a sandbox link opens past the list: `<id>` (a push's `beagle://sandbox/<id>`) →
  /// that run.
  ///
  /// Any other sandbox link opens the list, never the pair sheet.
  nonisolated static func links(_ segments: [String]) -> [any Hashable]? {
    guard segments.count == 1, let id = segments.first, isRunID(id) else { return [] }
    return [SandboxRunRoute(id: id, title: id)]
  }

  /// Whether `id` could be a run id: lowercase letters, digits, `-` and `_` (what serve accepts).
  nonisolated static func isRunID(_ id: String) -> Bool {
    !id.isEmpty && id.count <= 128 && !id.hasPrefix("-")
      && id.unicodeScalars.allSatisfy {
        ("a"..."z").contains($0) || ("0"..."9").contains($0) || $0 == "-" || $0 == "_"
      }
  }
}

/// Sandbox's first screen.
///
/// It declares where sandbox's screens navigate (and scout's, for a run's mirrored project), so
/// the home screen needs no sandbox routes.
struct SandboxRoot: View {
  let api: BeagleAPI

  var body: some View {
    SandboxListView(api: api)
      .navigationDestination(for: SandboxRunRoute.self) { route in
        SandboxRunView(api: api, route: route)
      }
      .navigationDestination(for: ProjectRoute.self) { route in
        ProjectView(api: api, route: route)
      }
      .navigationDestination(for: TaskRoute.self) { route in
        TaskView(api: api, route: route)
      }
  }
}
