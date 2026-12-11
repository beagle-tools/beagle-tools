import BeagleAPI
import BeagleUI
import SwiftUI

/// One recap, like the `beagle recap` TUI: Summary, Diff and Comments tabs under a segmented
/// picker.
///
/// It loads the recap itself (`GET /v1/recap/{id}`) for the title and the Summary tab; the Diff
/// and Comments tabs load their own, larger, answers when shown. Read-only.
struct RecapView: View {
  let api: BeagleAPI
  let route: RecapRoute
  @State private var tab = Tab.summary
  @State private var remote = Remote<RecapDetail>()
  /// The server answered 404: no recap has this id (deleted on the Mac).
  @State private var missing = false

  /// The TUI's tabs, in its order.
  nonisolated enum Tab: String, CaseIterable, Hashable {
    case summary = "Summary"
    case diff = "Diff"
    case comments = "Comments"
  }

  /// Whether `error` is the server's 404 for an id with no recap.
  nonisolated static func isMissing(_ error: Error) -> Bool {
    if case .server(status: 404, _, _) = error as? APIError { return true }
    return false
  }

  var body: some View {
    VStack(spacing: 0) {
      Picker("Tab", selection: $tab) {
        ForEach(Tab.allCases, id: \.self) { Text($0.rawValue).tag($0) }
      }
      .pickerStyle(.segmented)
      .padding(.horizontal)
      .padding(.vertical, 8)
      .accessibilityIdentifier("recap.tabs")
      switch tab {
      case .summary: summary
      case .diff: RecapDiffView(api: api, route: route)
      case .comments: RecapCommentsView(api: api, route: route)
      }
    }
    .frame(maxHeight: .infinity, alignment: .top)
    .navigationTitle(remote.value?.manifest.label ?? route.id)
    .navigationBarTitleDisplayMode(.inline)
    .autoRefresh(load)
  }

  @ViewBuilder private var summary: some View {
    if missing && remote.value == nil {
      ContentUnavailableView {
        Label("No such recap", systemImage: "doc.text.magnifyingglass")
      } description: {
        Text("Your Mac has no recap called \(route.id); it may have been deleted.")
      } actions: {
        Button("Try again") { Task { await load() } }
      }
      .accessibilityIdentifier("recap.missing")
    } else {
      RemoteContent(remote: remote, retry: load) { recap in
        RecapSummaryView(recap: recap)
      }
    }
  }

  private func load() async {
    let result = await Remote.fetch { try await api.recap(id: route.id) }
    switch result {
    case .failure(let error): missing = Self.isMissing(error)
    case .success: missing = false
    case nil: break
    }
    remote.apply(result)
  }
}
