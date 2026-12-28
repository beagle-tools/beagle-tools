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
  @State private var model: MacDetail

  /// The Mac shown (its id).
  let id: String

  /// The screen for Mac `id`; checks the connection whenever the Mac changes.
  public init(id: String) { self.init(id: id, model: MacDetail()) }

  /// The screen for Mac `id`, drawn from `model` (tests hand in their own).
  init(id: String, model: MacDetail) {
    self.id = id
    _model = State(initialValue: model)
  }

  /// The view's content.
  public var body: some View {
    if let mac = pairing.macs.first(where: { $0.id == id }) {
      form(mac)
    } else {
      ContentUnavailableView("Not paired", systemImage: "desktopcomputer")
    }
  }

  private func form(_ mac: Mac) -> some View {
    @Bindable var model = model
    return Form {
      Section {
        TextField(mac.defaultLabel, text: $model.name)
          .autocorrectionDisabled()
          .submitLabel(.done)
          .onSubmit(rename)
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
        Button("Check again") { Task { await model.check(mac, in: pairing) } }
          .accessibilityIdentifier("mac.check")
        // The sheet hangs off a row: a .sheet on a Section inside a Form never shows.
        Button("Pair again") { model.showPair = true }
          .accessibilityIdentifier("mac.pairAgain")
          .sheet(isPresented: $model.showPair) { PairView() }
      }
      Section {
        Button("Remove this Mac", role: .destructive) { model.confirmRemove = true }
          .accessibilityIdentifier("mac.remove")
          .confirmationDialog(
            "Remove \(mac.label)?", isPresented: $model.confirmRemove, titleVisibility: .visible
          ) {
            // A dialog's buttons are pressed by the app's UI tests (MachinesTests); a package
            // test window can't finish presenting one. The work is `MacDetail.remove`, tested.
            Button("Remove", role: .destructive) { Task { await remove(mac) } }
              .accessibilityIdentifier("mac.remove.confirm")
          } message: {
            Text("It stops sending notifications to this phone, and its token is deleted.")
          }
      }
      if let problem = model.problem {
        Text(problem).foregroundStyle(.red).accessibilityIdentifier("mac.problem")
      }
    }
    .navigationTitle(mac.label)
    .onAppear { model.name = mac.name ?? "" }
    .onDisappear(perform: rename)
    .task(id: mac.server) { await model.check(mac, in: pairing) }
  }

  @ViewBuilder private var statusRow: some View {
    switch model.status {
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

  /// Saves the name typed (on Return, and on leaving the screen).
  private func rename() { pairing.rename(id, to: model.name) }

  private func remove(_ mac: Mac) async {
    if await model.remove(mac, from: pairing, push: push) { dismiss() }
  }
}

/// What the screen for one Mac knows and does, apart from drawing it.
@Observable @MainActor final class MacDetail {
  /// Whether the Mac answers.
  enum Status: Equatable {
    case unknown, checking
    case connected(ServerVersion)
    case failed(String)
  }

  /// The name being typed.
  var name = ""
  /// The pair screen is showing.
  var showPair = false
  /// Remove is waiting for its confirmation.
  var confirmRemove = false
  /// Whether the Mac answers, as last checked.
  private(set) var status: Status = .unknown
  /// Why the last remove failed.
  private(set) var problem: String?

  /// Checks `mac` answers `/v1/version` with its token; without a token it is unknown.
  func check(_ mac: Mac, in pairing: Pairing) async {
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

  /// Has `mac` forget this phone (best effort), then forgets it and its token; true when gone.
  func remove(_ mac: Mac, from pairing: Pairing, push: Push?) async -> Bool {
    await push?.forget(mac)
    do {
      try pairing.remove(mac.id)
      problem = nil
      return true
    } catch {
      problem = error.localizedDescription
      return false
    }
  }
}
