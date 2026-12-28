import BeagleAPI
import Foundation
import SwiftUI
import Testing

@testable import BeagleUI

/// Counts calls from a view (on the main actor, like the views).
@MainActor
final class Calls {
  var count = 0
  func call() { count += 1 }
}

/// Pulls to refresh: runs the `refresh` action `.refreshable` hands its content.
struct PullToRefresh: View {
  @Environment(\.refresh) private var refresh

  var body: some View {
    Button("pull") { Task { await refresh?() } }
  }
}

/// What a screen fetched from the Mac shows at each stage.
@MainActor
struct RemoteContentTests {
  func remote(_ results: Result<String, Error>?...) -> Remote<String> {
    var remote = Remote<String>()
    for result in results { remote.apply(result) }
    return remote
  }

  func show(_ remote: Remote<String>, retry: Calls = Calls()) -> Screen {
    Screen(
      RemoteContent(remote: remote, retry: { retry.call() }) { value in
        Text(value).accessibilityIdentifier("value")
      })
  }

  @Test func aSpinnerUntilTheFirstAnswer() async {
    let screen = show(Remote())
    await screen.settle()
    #expect(!screen.shows("value"))
    #expect(!screen.shows("Try again"))
  }

  @Test func theValueOnceItCame() async {
    let screen = show(remote(.success("hello")))
    await screen.settle()
    #expect(screen.label("value") == "hello")
    #expect(!screen.shows("remote.error"))
  }

  @Test func aFailedRefreshKeepsTheValueWithTheErrorOnTop() async {
    let screen = show(remote(.success("hello"), .failure(APIError.badResponse)))
    await screen.settle()
    #expect(screen.label("value") == "hello")
    #expect(screen.label("remote.error") == "The server's answer wasn't HTTP.")
  }

  @Test func nothingToShowOffersARetry() async {
    let retry = Calls()
    let screen = show(remote(.failure(APIError.unauthorized)), retry: retry)
    await screen.settle()
    #expect(screen.shows("Can't reach your Mac"))
    await screen.tap("Try again")
    await screen.settle(until: { retry.count == 1 })
  }

  @Test func aToolTurnedOffShowsTheMacsWords() async {
    let off = APIError.server(status: 404, code: "feature_off", message: "RCA is off")
    let screen = show(remote(.failure(off)))
    await screen.settle()
    #expect(screen.label("featureOff.message") == "RCA is off")
  }

  @Test func aCancelledFetchChangesNothing() async {
    let cancelled = await Remote<Int>.fetch { throw CancellationError() }
    #expect(cancelled == nil)
    let closed = await Remote<Int>.fetch { throw APIError.transport(URLError(.cancelled)) }
    #expect(closed == nil)
    var remote = Remote<Int>()
    remote.apply(.success(1))
    remote.apply(nil)
    #expect(remote.value == 1)
  }

  @Test func autoRefreshRunsOnShowAndOnPull() async {
    let calls = Calls()
    let screen = Screen(
      VStack { PullToRefresh() }.autoRefresh(every: .seconds(3600)) { calls.call() })
    await screen.settle(until: { calls.count == 1 })
    await screen.tap("pull")
    await screen.settle(until: { calls.count == 2 })
    await screen.close()
  }

  @Test func autoRefreshRepeatsEveryInterval() async {
    let calls = Calls()
    let screen = Screen(Text("x").autoRefresh(every: .milliseconds(1)) { calls.call() })
    await screen.settle(until: { calls.count >= 3 })
    await screen.close()
  }

  @Test func autoRefreshWaitsForAnActiveScene() async {
    let calls = Calls()
    let screen = Screen(
      Text("x").autoRefresh { calls.call() }.environment(\.scenePhase, .background))
    await screen.settle()
    #expect(calls.count == 0)
  }
}

/// The TUIs' spinner, and relative times.
@MainActor
struct SpinnerTests {
  @Test func spinsInTheTUIsFrames() async {
    let screen = Screen(Spinner())
    await screen.settle()
    #expect(screen.shows("working"))
    #expect(Spinner.frames.count == 10)
  }

  @Test func agoReadsRelativeTimes() {
    #expect(ago(nil) == nil)
    #expect(ago("not a time") == nil)
    let now = Date.now.formatted(.iso8601)
    #expect(ago(now)?.isEmpty == false)
  }
}

/// Scout Markdown, drawn natively.
@MainActor
struct MarkdownViewTests {
  @Test func aQuoteContinuesOnTheNextQuotedLine() {
    #expect(Markdown.blocks("> a\n> b") == [.quote("a\nb")])
  }

  @Test func drawsEveryKindOfBlock() async {
    let screen = Screen(
      MarkdownView(
        text: """
          # Title
          ### Smaller
          A paragraph with **bold**.
          - [x] done
          - [ ] open
          - plain
          1. numbered
          > a quote
          > on two lines

          ```text
          code
          ```

          <Filled in when the task closes.>
          """))
    await screen.settle()
    for label in ["Title", "Smaller", "done", "not done", "a quote", "numbered"] {
      #expect(screen.text.contains(label), "missing \(label)")
    }
  }
}
