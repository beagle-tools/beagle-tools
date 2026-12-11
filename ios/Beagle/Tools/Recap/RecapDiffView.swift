import BeagleAPI
import SwiftUI

/// The Diff tab of a recap (``RecapView``).
///
/// A placeholder until the diff screen lands (scout project recap-ios-screens, task 04): it will
/// load `api.recapDiff(id: route.id)` and show the diff per file. Keep this name and initializer.
struct RecapDiffView: View {
  let api: BeagleAPI
  let route: RecapRoute

  var body: some View {
    ContentUnavailableView(
      "Diff", systemImage: "plusminus",
      description: Text("Read this recap's diff on your Mac with `beagle recap`.")
    )
    .accessibilityIdentifier("recap.diff.placeholder")
  }
}
