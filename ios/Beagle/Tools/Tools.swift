import SwiftUI

/// Every tool the home screen lists, in order.
///
/// A tool with screens is a folder here (`Scout/`, `Rex/`, `Agent/`, `Tandem/`, `Sandbox/`) with
/// an entry point like ``ScoutTool``; the rest show as coming soon.
enum Tools {
  static let all: [Tool] = [
    ScoutTool.tool,
    RexTool.tool,
    AgentTool.tool,
    TandemTool.tool,
    SandboxTool.tool,
    .comingSoon(
      .recap,
      summary: "PR recaps: the diff plus a plain-language write-up of what it fixes and why"),
    .comingSoon(
      .standup,
      summary: "Standup reports: one overview, then a short write-up per ticket"),
    .comingSoon(
      .rca,
      summary: "Root-cause analysis workspaces: what broke, why, and how to fix it"),
  ]

  /// The tool with this id, if the app knows it.
  static func named(_ id: String) -> Tool? { all.first { $0.id == id } }

  /// The navigation stack a `beagle://<tool>/…` link opens: home → the tool → its screens.
  ///
  /// The tool routes its own link shapes. Nil for `beagle://pair` and links no tool knows.
  static func path(for url: URL) -> NavigationPath? {
    guard url.scheme?.lowercased() == "beagle", let id = url.host(), let tool = named(id),
      tool.isAvailable, let routes = tool.routes?(url.pathComponents.filter { $0 != "/" })
    else { return nil }
    var path = NavigationPath()
    path.append(HomeRoute.tool(id))
    for route in routes { path.append(route) }
    return path
  }

  /// Whether `url` is a push's link from a tool the app can't open there yet (no screens, like
  /// `beagle://recap/<id>`, or a shape its screens don't know): tapping it opens home rather
  /// than mistaking it for a pairing link.
  static func opensHome(_ url: URL) -> Bool {
    guard url.scheme?.lowercased() == "beagle", let id = url.host()?.lowercased() else {
      return false
    }
    return ToolIcon.named(id) != nil && path(for: url) == nil
  }
}
