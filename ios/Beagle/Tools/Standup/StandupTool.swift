import BeagleAPI
import SwiftUI

/// Standup's first screen: the latest report, with a button to every report.
///
/// It declares where standup's screens navigate, so the home screen needs no standup routes.
struct StandupRoot: View {
  let api: BeagleAPI

  var body: some View {
    StandupReportView(api: api, route: .latest)
      .toolbar {
        NavigationLink(value: StandupListRoute()) {
          Label("All reports", systemImage: "list.bullet")
        }
        .accessibilityIdentifier("standup.all")
      }
      .navigationDestination(for: StandupListRoute.self) { _ in
        StandupListView(api: api)
      }
      .navigationDestination(for: StandupRoute.self) { route in
        StandupReportView(api: api, route: route)
      }
      .navigationDestination(for: StandupTicketRoute.self) { route in
        StandupTicketView(api: api, route: route)
      }
  }
}

/// Standup on the home screen: the latest report (overview, diagrams, each ticket's write-up and
/// links), with every older report a tap away, read-only.
enum StandupTool {
  static let tool = Tool(
    id: ToolIcon.standup.id, name: ToolIcon.standup.name,
    summary: "Standup reports: one overview, then a short write-up per ticket",
    systemImage: ToolIcon.standup.systemImage,
    screen: { api in AnyView(StandupRoot(api: api)) },
    routes: links)

  /// The screens a standup link opens past the latest report: `<date>` (a push's
  /// `beagle://standup/<date>`) → that day's report.
  ///
  /// Any other standup link opens the latest report, never the pair sheet.
  nonisolated static func links(_ segments: [String]) -> [any Hashable]? {
    guard segments.count == 1, let date = segments.first, !date.isEmpty else { return [] }
    return [StandupRoute(date: date)]
  }
}
