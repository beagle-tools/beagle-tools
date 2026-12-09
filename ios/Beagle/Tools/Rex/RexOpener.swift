import BeagleAPI
import Foundation
import os

/// Opening a session in the Rex iPhone app: the Mac is asked to switch Rex to it, and does so as
/// soon as Rex is open and connected (it waits up to ``macWait``).
///
/// Beagle can't launch Rex itself: `UIApplication.open(rex://)` answers false from this app even
/// with `rex` in `LSApplicationQueriesSchemes`, though Safari opens it. So the tap says to
/// open Rex.
nonisolated enum RexOpener {
  /// How long the Mac waits for Rex to connect before it gives up on the switch.
  static let macWait = 15

  /// How long a tap waits for the Mac's answer.
  static let patience = Duration.seconds(2)

  private static let log = Logger(subsystem: "dev.beagletools.beagle", category: "rex")

  /// `POST /v1/rex/sessions/<id>/open`, waiting at most `limit`: true when the Mac queued it.
  ///
  /// Failures and a slow Mac are logged and answer false; the request keeps going past `limit`.
  static func ask(_ api: BeagleAPI, toOpen session: String, within limit: Duration = patience)
    async -> Bool
  {
    let (answers, answer) = AsyncStream<Bool>.makeStream()
    Task {
      do {
        answer.yield(try await api.openRexSession(session).queued)
      } catch {
        log.error("open \(session, privacy: .public) in Rex: \(error.localizedDescription)")
        answer.yield(false)
      }
      answer.finish()
    }
    Task {
      try? await Task.sleep(for: limit)
      answer.finish()
    }
    for await queued in answers { return queued }
    log.notice("open \(session, privacy: .public) in Rex: no answer from the Mac yet")
    return false
  }
}

extension RexSession {
  /// The session's name, or its id when Rex sent none.
  nonisolated var displayName: String { sessionName.isEmpty ? session : sessionName }

  /// The agent's last message (else the push's title), trimmed; nil when both are empty.
  nonisolated var lastMessage: String? {
    let text = body.trimmingCharacters(in: .whitespacesAndNewlines)
    let shown = text.isEmpty ? title.trimmingCharacters(in: .whitespacesAndNewlines) : text
    return shown.isEmpty ? nil : shown
  }
}
