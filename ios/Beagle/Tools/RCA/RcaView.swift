import BeagleAPI
import BeagleUI
import SwiftUI

/// One RCA, like the `beagle rca` TUI's detail pane: the header (severity, status, systems, tags,
/// times), its tickets and fix PRs, every section (each written one opens as Markdown), then its
/// diagrams.
///
/// It loads the RCA (`GET /v1/rca/{id}`); each diagram loads its own text. Read-only.
struct RcaView: View {
  let api: BeagleAPI
  let route: RcaRoute
  @State private var remote = Remote<RcaDetail>()
  /// The server answered 404: no RCA has this id (deleted or renamed on the Mac).
  @State private var missing = false

  /// Whether `error` is the server's 404.
  nonisolated static func isMissing(_ error: Error) -> Bool {
    if case .server(status: 404, _, _) = error as? APIError { return true }
    return false
  }

  var body: some View {
    content
      .navigationTitle(remote.value?.rca.title ?? route.id)
      .navigationBarTitleDisplayMode(.inline)
      .autoRefresh(load)
  }

  @ViewBuilder private var content: some View {
    if missing && remote.value == nil {
      ContentUnavailableView {
        Label("No such RCA", systemImage: "stethoscope")
      } description: {
        Text("Your Mac has no RCA called \(route.id); it may have been deleted.")
      } actions: {
        Button("Try again") { Task { await load() } }
      }
      .accessibilityIdentifier("rca.missing")
    } else {
      RemoteContent(remote: remote, retry: load) { detail in
        RcaDetailList(api: api, detail: detail)
      }
    }
  }

  private func load() async {
    let result = await Remote.fetch { try await api.rca(id: route.id) }
    switch result {
    case .failure(let error): missing = Self.isMissing(error)
    case .success: missing = false
    case nil: break
    }
    remote.apply(result)
  }
}

/// A loaded RCA: header, links, sections, diagrams.
struct RcaDetailList: View {
  let api: BeagleAPI
  let detail: RcaDetail

  private var rca: RcaRow { detail.rca }

  var body: some View {
    List {
      RcaHeader(rca: rca)
      if !detail.tickets.isEmpty || !rca.prs.isEmpty {
        Section("Tickets and PRs") {
          ForEach(detail.tickets, id: \.self) { ticket in
            RcaLink(url: ticket, systemImage: "ticket", id: "rca.ticket")
          }
          ForEach(rca.prs, id: \.self) { pr in
            RcaLink(url: pr, systemImage: "arrow.triangle.pull", id: "rca.pr")
          }
        }
      }
      Section("Sections") {
        ForEach(detail.sections) { section in
          if section.present {
            NavigationLink(
              value: RcaSectionRoute(id: rca.id, name: section.name, title: section.title)
            ) {
              Text(section.title)
            }
            .accessibilityIdentifier("rca.section.\(section.name)")
          } else {
            HStack {
              Text(section.title)
              Spacer()
              Text("not written yet").font(.caption)
            }
            .foregroundStyle(.tertiary)
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("rca.section.\(section.name)")
          }
        }
      }
      ForEach(Array(detail.diagrams.enumerated()), id: \.element) { index, name in
        Section {
          RcaDiagramView(api: api, id: rca.id, n: index + 1, name: name)
        } header: {
          Text(name).font(.caption.monospaced()).textCase(nil)
        }
      }
    }
    .accessibilityIdentifier("rca.detail")
  }
}

/// The words the header and links show, kept pure so tests can read them.
nonisolated enum RcaFacts {
  /// `acme/widgets#42` for a GitHub PR or issue; else the link's last path segment (`ABC-123`);
  /// else the link as given.
  static func linkLabel(_ url: String) -> String {
    guard let parsed = URL(string: url), let host = parsed.host() else { return url }
    let parts = parsed.pathComponents.filter { $0 != "/" }
    if host == "github.com", parts.count == 4, ["pull", "issues"].contains(parts[2]) {
      return "\(parts[0])/\(parts[1])#\(parts[3])"
    }
    return parts.last ?? host
  }

  /// The RCA's timestamps it has, oldest first: (`opened`, …), (`updated`, …), (`published`, …).
  static func times(_ rca: RcaRow) -> [(label: String, timestamp: String)] {
    [("opened", rca.created), ("updated", rca.updated), ("published", rca.publishedAt)]
      .compactMap { pair in pair.1.map { (label: pair.0, timestamp: $0) } }
  }
}

/// Severity, status (and what it means), archived and published marks, the title, systems, tags
/// and times.
private struct RcaHeader: View {
  let rca: RcaRow

  var body: some View {
    Section {
      VStack(alignment: .leading, spacing: 6) {
        HStack {
          RcaSeverityBadge(severity: rca.severity)
          RcaStatusBadge(status: rca.status)
          Spacer()
          if rca.archived {
            Label("archived", systemImage: "archivebox").font(.caption).foregroundStyle(.secondary)
          }
          if rca.published {
            Label("published", systemImage: "globe").font(.caption).foregroundStyle(.secondary)
          }
        }
        Text(rca.title)
          .font(.headline)
          .accessibilityIdentifier("rca.title")
        Text(rca.status.meaning).font(.caption).foregroundStyle(.secondary)
        Text(rca.id)
          .font(.caption.monospaced())
          .foregroundStyle(.secondary)
          .accessibilityIdentifier("rca.id")
        if !rca.systems.isEmpty {
          Label(rca.systems.joined(separator: " · "), systemImage: "square.stack.3d.up")
            .font(.caption)
            .foregroundStyle(.secondary)
            .accessibilityIdentifier("rca.systems")
        }
        if !rca.tags.isEmpty {
          Label(rca.tags.joined(separator: " · "), systemImage: "tag")
            .font(.caption)
            .foregroundStyle(.secondary)
        }
        ForEach(RcaFacts.times(rca), id: \.label) { time in
          if let when = ago(time.timestamp) {
            Text("\(time.label) \(when)").font(.caption).foregroundStyle(.secondary)
          }
        }
      }
      .textSelection(.enabled)
    }
  }
}

/// A ticket or PR that opens in the browser, labelled `acme/widgets#42`.
private struct RcaLink: View {
  let url: String
  let systemImage: String
  let id: String

  var body: some View {
    if let link = URL(string: url) {
      Link(destination: link) { Label(RcaFacts.linkLabel(url), systemImage: systemImage) }
        .accessibilityIdentifier(id)
    } else {
      Label(url, systemImage: systemImage).foregroundStyle(.secondary)
    }
  }
}

/// One diagram, loaded by its index, in monospace and scrolling sideways so wide art never wraps.
struct RcaDiagramView: View {
  let api: BeagleAPI
  let id: String
  let n: Int
  let name: String
  @State private var remote = Remote<RcaDiagram>()

  var body: some View {
    RemoteContent(remote: remote, retry: load) { diagram in
      ScrollView(.horizontal) {
        Text(diagram.text.trimmingCharacters(in: .newlines))
          .font(.system(.caption, design: .monospaced))
          .fixedSize(horizontal: true, vertical: false)
          .textSelection(.enabled)
          .padding(.vertical, 4)
      }
    }
    .accessibilityIdentifier("rca.diagram.\(name)")
    .task(id: name) { await load() }
  }

  private func load() async {
    remote.apply(await Remote.fetch { try await api.rcaDiagram(id: id, n: n) })
  }
}
