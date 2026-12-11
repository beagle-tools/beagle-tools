import BeagleAPI
import SwiftUI

/// The Comments tab of a recap (``RecapView``).
///
/// A placeholder until the comments screen lands (scout project recap-ios-screens, task 05): it
/// will load `api.recapComments(id: route.id)` and show each thread with its agent review. Keep
/// this name and initializer.
struct RecapCommentsView: View {
  let api: BeagleAPI
  let route: RecapRoute

  var body: some View {
    ContentUnavailableView(
      "Comments", systemImage: "text.bubble",
      description: Text("Read this recap's comment threads on your Mac with `beagle recap`.")
    )
    .accessibilityIdentifier("recap.comments.placeholder")
  }
}
