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
