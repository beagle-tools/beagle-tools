import BeagleAPI
import BeaglePairing
import BeaglePush
import SwiftUI

/// Settings → Macs → one Mac: your name for it, its address and whether it answers, Pair again,
/// and Remove (docs/multi-mac.md).
///
/// Reads the `Pairing` from the environment, and the `Push` when the app has one: Remove first
/// asks the Mac to forget this phone, so it stops pushing to it, then deletes its token.
public struct MacDetailView: View {
  @Environment(Pairing.self) private var pairing
  @Environment(Push.self) private var push: Push?
  @Environment(\.dismiss) private var dismiss
  @State private var name = ""
  @State private var showPair = false
  @State private var confirmRemove = false
  @State private var status: Status = .unknown
  @State private var problem: String?

  /// The Mac shown (its id).
  let id: String

  enum Status: Equatable {
    case unknown, checking
    case connected(ServerVersion)
    case failed(String)
  }

  /// The screen for Mac `id`; checks the connection whenever the Mac changes.
  public init(id: String) { self.id = id }

  /// The view's content.
  public var body: some View {
    if let mac = pairing.macs.first(where: { $0.id == id }) {
      form(mac)
    } else {
      ContentUnavailableView("Not paired", systemImage: "desktopcomputer")
    }
  }

  private func form(_ mac: Mac) -> some View {
    Form {
      Section {
        TextField(mac.defaultLabel, text: $name)
          .autocorrectionDisabled()
          .submitLabel(.done)
          .onSubmit { pairing.rename(id, to: name) }
          .accessibilityIdentifier("mac.name")
      } header: {
        Text("Name")
      } footer: {
        Text("Shown in the menu at the top and on this Mac's notifications.")
      }
      Section("Server") {
        LabeledContent("Address", value: pairing.link(for: mac)?.displayName ?? "")
          .accessibilityIdentifier("settings.server")
        statusRow
        Button("Check again") { Task { await check(mac) } }
        // The sheet hangs off a row: a .sheet on a Section inside a Form never shows.
        Button("Pair again") { showPair = true }
          .sheet(isPresented: $showPair) { PairView() }
      }
      Section {
        Button("Remove this Mac", role: .destructive) { confirmRemove = true }
          .accessibilityIdentifier("mac.remove")
          .confirmationDialog(
            "Remove \(mac.label)?", isPresented: $confirmRemove, titleVisibility: .visible
          ) {
            Button("Remove", role: .destructive) { Task { await remove(mac) } }
              .accessibilityIdentifier("mac.remove.confirm")
          } message: {
            Text("It stops sending notifications to this phone, and its token is deleted.")
          }
      }
      if let problem {
        Text(problem).foregroundStyle(.red)
      }
    }
    .navigationTitle(mac.label)
    .onAppear { name = mac.name ?? "" }
    .onDisappear { pairing.rename(id, to: name) }
    .task(id: mac.server) { await check(mac) }
  }

  @ViewBuilder private var statusRow: some View {
    switch status {
    case .unknown, .checking:
      LabeledContent("Status") { ProgressView() }
    case .connected(let version):
      LabeledContent("Status", value: "Connected · beagle \(version.beagle)")
        .accessibilityIdentifier("settings.connected")
    case .failed(let message):
      LabeledContent("Status") {
        Text(message).foregroundStyle(.red).multilineTextAlignment(.trailing)
      }
    }
  }

  private func check(_ mac: Mac) async {
    guard let api = pairing.api(for: mac) else {
      status = .unknown
      return
    }
    status = .checking
    do {
      status = .connected(try await api.version())
    } catch {
      status = .failed(error.localizedDescription)
    }
  }

  private func remove(_ mac: Mac) async {
    await push?.forget(mac)
    do {
      try pairing.remove(mac.id)
      problem = nil
      dismiss()
    } catch {
      problem = error.localizedDescription
    }
  }
}
