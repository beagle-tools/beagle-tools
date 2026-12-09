import BeagleAPI
import BeagleUI
import SwiftUI

/// Where each Rex session stands: one row per session whose agent is done or needs you.
///
/// Newest first; tapping a row opens the Rex app at that session.
///
/// `highlight` is the session a tapped notification is about: its row is tinted and scrolled to
/// (the plain list when it is no longer there).
struct RexSessionListView: View {
  let api: BeagleAPI
  let highlight: String?
  @State private var remote = Remote<RexSessionList>()
  /// Why the last tap couldn't open Rex, shown as an alert.
  @State private var outcome: Outcome?

  @Environment(\.openURL) private var openURL

  struct Outcome {
    let title: String
    let message: String
  }

  var body: some View {
    RemoteContent(remote: remote, retry: load) { list in
      if list.sessions.isEmpty {
        ContentUnavailableView(
          "No sessions need you", systemImage: "terminal",
          description: Text(
            "When an agent in a Rex session finishes or needs you, it shows up here until it "
              + "gets back to work."))
      } else {
        ScrollViewReader { proxy in
          List(list.sessions) { session in
            row(session)
          }
          .accessibilityIdentifier("rex.sessions")
          .onAppear {
            if let highlight { proxy.scrollTo(highlight, anchor: .center) }
          }
        }
      }
    }
    .navigationTitle("Rex")
    .autoRefresh(load)
    .alert(
      outcome?.title ?? "",
      isPresented: Binding(get: { outcome != nil }, set: { if !$0 { outcome = nil } })
    ) {
      Button("OK", role: .cancel) {}
    } message: {
      Text(outcome?.message ?? "")
    }
  }

  private func row(_ session: RexSession) -> some View {
    let highlighted = session.id == highlight
    return Button {
      openRex()
    } label: {
      RexSessionRow(session: session)
        .contentShape(Rectangle())
    }
    .buttonStyle(.plain)
    .listRowBackground(highlighted ? Color.accentColor.opacity(0.15) : nil)
    .accessibilityIdentifier("rex.session.\(session.id)")
    .accessibilityAddTraits(highlighted ? .isSelected : [])
    .id(session.id)
  }

  /// Opens Rex through the user's "Open Rex" shortcut.
  private func openRex() {
    openURL(RexOpener.shortcut) { opened in
      guard !opened else { return }
      outcome = Outcome(
        title: "Couldn't open Shortcuts",
        message: "Beagle opens Rex with a shortcut named “\(RexOpener.shortcutName)” "
          + "(one action: Open App → Rex).")
    }
  }

  private func load() async {
    remote.apply(await Remote.fetch { try await api.rexSessions() })
  }
}

struct RexSessionRow: View {
  let session: RexSession

  var body: some View {
    VStack(alignment: .leading, spacing: 4) {
      HStack(alignment: .firstTextBaseline) {
        Text(session.displayName).font(.headline).lineLimit(1)
        if !session.tab.isEmpty {
          Text(session.tab).font(.subheadline).foregroundStyle(.secondary).lineLimit(1)
        }
        Spacer()
        if let when = ago(session.time) {
          Text(when).font(.caption).foregroundStyle(.secondary)
        }
      }
      RexStateBadge(state: session.state)
      if let message = session.lastMessage {
        Text(message)
          .font(.footnote)
          .foregroundStyle(.secondary)
          .lineLimit(2)
          .frame(maxWidth: .infinity, alignment: .leading)
      }
    }
    .padding(.vertical, 2)
  }
}

/// "needs you" or "done", coloured like the TUIs.
struct RexStateBadge: View {
  let state: RexSessionState

  var body: some View {
    Text(state.label)
      .font(.caption.bold())
      .foregroundStyle(state.color)
      .padding(.horizontal, 6)
      .padding(.vertical, 2)
      .background(state.color.opacity(0.15), in: Capsule())
  }
}

extension RexSessionState {
  var label: String {
    switch self {
    case .blocked: "needs you"
    case .done: "done"
    case .unknown: "idle"
    }
  }

  var color: Color {
    switch self {
    case .blocked: .red
    case .done: .green
    case .unknown: .secondary
    }
  }
}
