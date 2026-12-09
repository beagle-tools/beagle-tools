import Foundation

/// Opening the Rex iPhone app from a session row.
///
/// Beagle can't launch Rex directly: `UIApplication.open(rex://…)` answers false from this app
/// (and `canOpenURL` too, even with `rex` in `LSApplicationQueriesSchemes`), though Safari opens
/// it. Shortcuts opens fine, so a tap runs the user's "Open Rex" shortcut (one action: Open App →
/// Rex). Rex has no link to a session, so it opens where it was.
nonisolated enum RexOpener {
  /// The shortcut a tap runs.
  static let shortcutName = "Open Rex"

  /// `shortcuts://run-shortcut?name=Open%20Rex`.
  static let shortcut: URL = {
    var parts = URLComponents()
    parts.scheme = "shortcuts"
    parts.host = "run-shortcut"
    parts.queryItems = [URLQueryItem(name: "name", value: shortcutName)]
    guard let url = parts.url else { preconditionFailure("the shortcut URL is valid") }
    return url
  }()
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
