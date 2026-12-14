import BeagleAPI
import BeagleUI
import SwiftUI

/// Settings → Features: a switch per beagle tool, as the Mac lists them (BeagleUI's FeatureStore).
///
/// Turning a tool off first asks the Mac what would stop (a dry run) and waits for Turn off in
/// ``FeatureConfirmSheet``; turning one on is immediate. A refusal (`409`) shows the Mac's words;
/// live work (`feature_busy`) offers Turn off anyway. Core tools are a footnote, Crew is Mac only.
struct FeaturesView: View {
  @Environment(FeatureStore.self) private var store
  /// A dry run waiting for Turn off.
  @State private var pending: Pending?
  /// A refused or failed switch.
  @State private var refusal: Refusal?
  /// The tool whose dry run is running.
  @State private var checking: String?
  /// Notes and failed steps from the last switch.
  @State private var outcome: String?

  struct Pending: Identifiable {
    let feature: FeatureList.Feature
    let change: FeatureChange
    var id: String { feature.id }
  }

  struct Refusal: Identifiable {
    let feature: FeatureList.Feature
    let message: String
    /// Live work refused it (`feature_busy`): offer Turn off anyway.
    let busy: Bool
    var id: String { feature.id }
  }

  var body: some View {
    Form {
      if store.unreachable {
        Section {
          Label("Your Mac isn't reachable", systemImage: "wifi.exclamationmark")
            .foregroundStyle(.secondary)
            .accessibilityIdentifier("features.unreachable")
        }
      }
      if let error = store.error {
        Section { Text(error).foregroundStyle(.red).accessibilityIdentifier("features.error") }
      }
      if let list = store.list {
        if list.switchable.isEmpty {
          Section {
            Text("This Mac's beagle has no feature switches: every tool is on. Update beagle.")
              .accessibilityIdentifier("features.none")
          }
        } else {
          tools(list)
        }
        if !list.problems.isEmpty {
          Section("Problems on the Mac") {
            ForEach(list.problems, id: \.self) { Text($0) }
          }
        }
      } else if !store.unreachable && store.error == nil {
        ProgressView().frame(maxWidth: .infinity)
      }
    }
    .navigationTitle("Features")
    .task { await store.refresh() }
    .refreshable { await store.refresh() }
    .sheet(item: $pending) { pending in
      FeatureConfirmSheet(feature: pending.feature, change: pending.change) {
        self.pending = nil
        Task { await turn(pending.feature, on: false) }
      }
    }
    .alert(
      refusal.map { "Can't turn \($0.feature.name) \($0.busy ? "off yet" : "that way")" } ?? "",
      isPresented: Binding(get: { refusal != nil }, set: { if !$0 { refusal = nil } }),
      presenting: refusal
    ) { refusal in
      if refusal.busy {
        Button("Turn off anyway", role: .destructive) {
          Task { await turn(refusal.feature, on: false, force: true) }
        }
        Button("Cancel", role: .cancel) {}
      } else {
        Button("OK", role: .cancel) {}
      }
    } message: { refusal in
      Text(refusal.message)
    }
  }

  private func tools(_ list: FeatureList) -> some View {
    let core = list.core.map(\.name).joined(separator: ", ")
    let busy = store.switching != nil || checking != nil || store.unreachable
    return Section {
      ForEach(list.switchable) { feature in
        row(feature, disabled: busy)
      }
      if let name = list.features.first(where: { $0.id == store.switching })?.name {
        Label("Switching \(name)… this can take a few minutes.", systemImage: "hourglass")
          .font(.footnote)
          .foregroundStyle(.secondary)
          .accessibilityIdentifier("features.progress")
      }
    } header: {
      Text("Tools")
    } footer: {
      VStack(alignment: .leading, spacing: 6) {
        if let outcome {
          Text(outcome).accessibilityIdentifier("features.outcome")
        }
        Text(
          "Off hides a tool here and on the Mac and stops its background parts. Nothing is deleted."
        )
        if !core.isEmpty {
          Text("Always on: \(core).").accessibilityIdentifier("features.core")
        }
      }
    }
  }

  @ViewBuilder private func row(_ feature: FeatureList.Feature, disabled: Bool) -> some View {
    let label = VStack(alignment: .leading, spacing: 2) {
      Text(feature.name)
      if let caption = Self.caption(feature, hasScreens: Tools.named(feature.id) != nil) {
        Text(caption).font(.footnote).foregroundStyle(.secondary)
      }
    }
    if store.switching == feature.id || checking == feature.id {
      HStack {
        label
        Spacer()
        ProgressView().accessibilityIdentifier("features.working.\(feature.id)")
      }
    } else {
      Toggle(isOn: Binding(get: { feature.on }, set: { flip(feature, on: $0) })) { label }
        .disabled(disabled)
        .accessibilityIdentifier("features.toggle.\(feature.id)")
    }
  }

  /// The line under a tool's name: what it is, and `Mac only` for a tool with no phone screens.
  nonisolated static func caption(_ feature: FeatureList.Feature, hasScreens: Bool) -> String? {
    let parts = [hasScreens ? nil : "Mac only", feature.summary.isEmpty ? nil : feature.summary]
    let text = parts.compactMap { $0 }.joined(separator: " · ")
    return text.isEmpty ? nil : text
  }

  /// What to say after a switch: its notes, and any step that failed (the switch still happened).
  nonisolated static func outcome(of change: FeatureChange) -> String? {
    var lines = change.notes
    for step in change.failed {
      lines.append("Failed: \(step.what) — \(step.message)")
    }
    return lines.isEmpty ? nil : lines.joined(separator: "\n")
  }

  private func flip(_ feature: FeatureList.Feature, on: Bool) {
    Task {
      if on {
        await turn(feature, on: true)
        return
      }
      checking = feature.id
      defer { checking = nil }
      do {
        pending = Pending(feature: feature, change: try await store.dryRun(off: feature.id))
      } catch {
        refuse(feature, error)
      }
    }
  }

  private func turn(_ feature: FeatureList.Feature, on: Bool, force: Bool = false) async {
    do {
      outcome = Self.outcome(of: try await store.turn(feature.id, on: on, force: force))
    } catch {
      refuse(feature, error)
    }
  }

  private func refuse(_ feature: FeatureList.Feature, _ error: Error) {
    var busy = false
    if case APIError.server(409, "feature_busy", _) = error { busy = true }
    refusal = Refusal(feature: feature, message: FeatureOffView.refusal(error), busy: busy)
  }
}
