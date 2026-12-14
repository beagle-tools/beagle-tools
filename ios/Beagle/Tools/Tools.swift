import SwiftUI

/// Every tool the home screen lists, in order.
///
/// Each tool is a folder here (`Scout/`, `Rex/`, `Agent/`, `Tandem/`, `Sandbox/`, `Recap/`,
/// `Standup/`, `RCA/`) with an entry point like ``ScoutTool``.
enum Tools {
  static let all: [Tool] = [
    ScoutTool.tool,
    RexTool.tool,
    AgentTool.tool,
    TandemTool.tool,
    SandboxTool.tool,
    RecapTool.tool,
    StandupTool.tool,
    RcaTool.tool,
  ]

  /// The tool with this id, if the app knows it.
  static func named(_ id: String) -> Tool? { all.first { $0.id == id } }

  /// The tools home lists: those `isOn` (the Mac's feature switches) says are on.
  static func visible(isOn: (String) -> Bool) -> [Tool] { all.filter { isOn($0.id) } }

  /// The tool a `beagle://<tool>/…` link is for, when the app has its screens and it is off.
  static func offTool(_ url: URL, isOn: (String) -> Bool) -> String? {
    guard url.scheme?.lowercased() == "beagle", let id = url.host()?.lowercased(),
      named(id) != nil, !isOn(id)
    else { return nil }
    return id
  }

  /// The navigation stack a `beagle://<tool>/…` link opens: home → the tool → its screens.
  ///
  /// The tool routes its own link shapes. Nil for `beagle://pair` and links no tool knows.
  static func path(for url: URL) -> NavigationPath? {
    guard url.scheme?.lowercased() == "beagle", let id = url.host(), let tool = named(id),
      let routes = tool.routes?(url.pathComponents.filter { $0 != "/" })
    else { return nil }
    var path = NavigationPath()
    path.append(HomeRoute.tool(id))
    for route in routes { path.append(route) }
    return path
  }

  /// Whether `url` is a push's link from a tool in a shape its screens don't know (like
  /// `beagle://scout/projects/<id>/log`): tapping it opens home rather than mistaking it for a
  /// pairing link.
  static func opensHome(_ url: URL) -> Bool {
    guard url.scheme?.lowercased() == "beagle", let id = url.host()?.lowercased() else {
      return false
    }
    return ToolIcon.named(id) != nil && path(for: url) == nil
  }
}
