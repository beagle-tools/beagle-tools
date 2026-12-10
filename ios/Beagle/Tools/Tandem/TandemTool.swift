import BeagleAPI
import SwiftUI

/// Tandem on the home screen: the PR review queue and each PR's agent review, read-only.
enum TandemTool {
  static let tool = Tool(
    id: ToolIcon.tandem.id, name: ToolIcon.tandem.name,
    summary: "Review PRs as a queue, with local agent reviews",
    systemImage: ToolIcon.tandem.systemImage,
    screen: { api in AnyView(TandemRoot(api: api)) },
    routes: links)

  /// The screens a tandem link opens past the queue: `<owner>/<repo>/<n>` → that PR's review.
  ///
  /// Any other tandem link opens the queue, never the pair sheet.
  nonisolated static func links(_ segments: [String]) -> [any Hashable]? {
    guard segments.count == 3, !segments[0].isEmpty, !segments[1].isEmpty,
      let number = Int(segments[2]), number > 0
    else { return [] }
    return [TandemPRRoute(repo: "\(segments[0])/\(segments[1])", number: number)]
  }
}

/// Tandem's first screen.
///
/// It declares where tandem's screens navigate, so the home screen needs no tandem routes.
struct TandemRoot: View {
  let api: BeagleAPI

  var body: some View {
    TandemQueueView(api: api)
      .navigationDestination(for: TandemPRRoute.self) { route in
        TandemPRView(api: api, route: route)
      }
  }
}
