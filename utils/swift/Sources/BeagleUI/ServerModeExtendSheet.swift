import BeagleAPI
import SwiftUI

/// The sheet the server-mode timer opens: give the Mac 1, 2, 4 or 8 more hours.
///
/// Each choice calls `POST /v1/server-mode/extend` and hands the answer (server mode as it is
/// now) to `onExtended`; a failure stays in the sheet, with the Mac's refusal shown as-is.
struct ServerModeExtendSheet: View {
  /// Server mode as the card last saw it; nil until it first loads (a push link can open the
  /// sheet before then).
  let mode: ServerMode?
  /// The paired server's client.
  let api: BeagleAPI?
  /// Called with the answer of a successful extend, before the sheet closes.
  let onExtended: (ServerMode) -> Void

  @Environment(\.dismiss) private var dismiss
  /// The hours being sent, while a request is out.
  @State private var sending: Int?
  @State private var error: String?

  var body: some View {
    NavigationStack {
      List {
        Section {
          now
        }
        Section {
          ForEach(ServerMode.extendChoices, id: \.self) { hours in
            choice(hours)
          }
        } header: {
          Text("Keep the Mac up for")
        } footer: {
          if let mode, !mode.canExtend {
            Text(Self.notExtendable(mode))
              .accessibilityIdentifier("serverMode.extend.unavailable")
          }
        }
        if let error {
          Section {
            Label(error, systemImage: "exclamationmark.triangle")
              .font(.footnote)
              .foregroundStyle(.red)
              .accessibilityIdentifier("serverMode.extend.error")
          }
        }
      }
      .navigationTitle("Extend server mode")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Cancel") { dismiss() }
            .accessibilityIdentifier("serverMode.extend.cancel")
        }
      }
    }
    .presentationDetents([.medium, .large])
    .interactiveDismissDisabled(sending != nil)
  }

  /// The current state: `Server mode: on · 2h left`, and when it ends.
  @ViewBuilder private var now: some View {
    if let mode {
      VStack(alignment: .leading, spacing: 4) {
        Text(mode.summary).font(.headline)
          .accessibilityIdentifier("serverMode.extend.summary")
        if let end = Timestamp.date(mode.until) {
          Text("The Mac sleeps at \(end.formatted(date: .omitted, time: .shortened)).")
            .font(.footnote).foregroundStyle(.secondary)
        }
      }
    } else {
      HStack {
        Text("Checking server mode…")
        Spacer()
        ProgressView()
      }
    }
  }

  private func choice(_ hours: Int) -> some View {
    Button {
      Task { await extend(hours) }
    } label: {
      HStack {
        Text("+\(hours)h").font(.body.monospacedDigit().bold())
        Spacer()
        if sending == hours {
          ProgressView()
        } else if let end = mode?.end(extendedBy: hours) {
          Text("until \(end.formatted(date: .omitted, time: .shortened))")
            .foregroundStyle(.secondary)
        }
      }
    }
    .disabled(sending != nil || mode?.canExtend != true || api == nil)
    .accessibilityLabel("Add \(hours) \(hours == 1 ? "hour" : "hours")")
    .accessibilityIdentifier("serverMode.extend.\(hours)")
  }

  private func extend(_ hours: Int) async {
    guard let api, sending == nil else { return }
    sending = hours
    error = nil
    defer { sending = nil }
    do {
      let mode = try await api.extendServerMode(hours: Double(hours))
      onExtended(mode)
      dismiss()
    } catch {
      self.error = ServerMode.extendFailure(error)
    }
  }

  /// Why a session can't be extended, worded like the Mac's own refusal.
  nonisolated static func notExtendable(_ mode: ServerMode) -> String {
    mode.on
      ? "This session has no end time: it runs until `beagle server-mode off`."
      : "Server mode is off. Start it on the Mac with `beagle server-mode on -t <hours>`."
  }
}
