import BeagleAPI
import SwiftUI

/// One beagle tool on the home screen, named like its `beagle <id>` subcommand.
///
/// It gives its root screen. Each tool lives in its own folder under `Tools/` and registers itself
/// in ``Tools/all``.
struct Tool: Identifiable {
  /// The `beagle` subcommand, e.g. "scout".
  let id: String
  /// The name on the home screen.
  let name: String
  /// One line on what it is, like `beagle --help`.
  let summary: String
  /// The SF Symbol shown beside it.
  let systemImage: String
  /// The tool's first screen, given the paired server.
  let screen: @MainActor (BeagleAPI) -> AnyView
  /// The screens a `beagle://<id>/…` link opens past the tool's first one, given the link's path
  /// segments (a tapped notification's link, docs/serve-push.md); nil for a link it doesn't know.
  var routes: (([String]) -> [any Hashable]?)?
}
