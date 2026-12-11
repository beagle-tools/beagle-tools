import BeagleAPI
import BeagleUI
import SwiftUI

/// One section of an RCA as Markdown (`GET /v1/rca/{id}/sections/{name}`).
///
/// A section deleted since the RCA loaded says it isn't written yet. Read-only.
struct RcaSectionView: View {
  let api: BeagleAPI
  let route: RcaSectionRoute
  @State private var remote = Remote<RcaSection>()
  /// The server answered 404: the section's file doesn't exist (any more).
  @State private var missing = false

  var body: some View {
    content
      .navigationTitle(route.title)
      .navigationBarTitleDisplayMode(.inline)
      .autoRefresh(load)
  }

  @ViewBuilder private var content: some View {
    if missing && remote.value == nil {
      ContentUnavailableView(
        "Not written yet", systemImage: "doc",
        description: Text("\(route.title) hasn't been written for this RCA yet.")
      )
      .accessibilityIdentifier("rca.section.missing")
    } else {
      RemoteContent(remote: remote, retry: load) { section in
        ScrollView {
          MarkdownView(text: section.markdown)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding()
            .accessibilityIdentifier("rca.section.markdown")
        }
      }
    }
  }

  private func load() async {
    let result = await Remote.fetch { try await api.rcaSection(id: route.id, name: route.name) }
    switch result {
    case .failure(let error): missing = RcaView.isMissing(error)
    case .success: missing = false
    case nil: break
    }
    remote.apply(result)
  }
}
