import BeagleAPI
import SwiftUI

/// Before turning a tool off: what the Mac would do (from a dry run of `PUT /v1/features/{id}`),
/// and Turn off.
struct FeatureConfirmSheet: View {
  let feature: FeatureList.Feature
  /// The dry run's answer.
  let change: FeatureChange
  let turnOff: () -> Void
  @Environment(\.dismiss) private var dismiss

  var body: some View {
    NavigationStack {
      List {
        if !change.notes.isEmpty {
          Section("Note") {
            ForEach(Array(change.notes.enumerated()), id: \.offset) { _, note in
              Label(note, systemImage: "info.circle")
            }
          }
        }
        Section {
          if change.steps.isEmpty {
            Text("Nothing runs in the background for \(feature.name): it is only hidden.")
              .accessibilityIdentifier("features.confirm.noSteps")
          } else {
            ForEach(Array(change.steps.enumerated()), id: \.offset) { index, step in
              Label(step.what, systemImage: "stop.circle")
                .font(.callout)
                .accessibilityIdentifier("features.confirm.step.\(index)")
            }
          }
        } header: {
          Text("On your Mac this will")
        } footer: {
          Text(
            "\(feature.name) disappears from the app and the beagle command. Its data stays on "
              + "the Mac, and turning it back on restores everything.")
        }
        Section {
          Button(role: .destructive) {
            turnOff()
          } label: {
            Text("Turn off \(feature.name)").frame(maxWidth: .infinity)
          }
          .accessibilityIdentifier("features.confirm.turnOff")
        }
      }
      .navigationTitle("Turn off \(feature.name)?")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("Cancel") { dismiss() }
            .accessibilityIdentifier("features.confirm.cancel")
        }
      }
    }
    .presentationDetents([.medium, .large])
  }
}
