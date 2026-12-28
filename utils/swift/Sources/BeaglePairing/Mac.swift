import BeagleAPI
import Foundation

/// One paired Mac: where it is, your name for it, and which machine it said it is.
///
/// Its token is not here: it lives in the Keychain under ``tokenAccount``.
public struct Mac: Codable, Hashable, Identifiable, Sendable {
  /// Made by the phone when the Mac is first paired; stays when its address or token changes.
  public let id: String
  /// Your name for it; nil shows the default label.
  public var name: String?
  /// The server's origin, e.g. `https://studio.example.ts.net:<port>`.
  public var server: URL
  /// What its `/v1/version` said it is; nil for an older `beagle serve`.
  public var machine: ServerMachine?

  /// A Mac (for tests and previews).
  public init(id: String, name: String? = nil, server: URL, machine: ServerMachine? = nil) {
    self.id = id
    self.name = name
    self.server = server
    self.machine = machine
  }

  /// The Keychain account holding its token.
  public var tokenAccount: String { "beagle-serve-token.\(id)" }

  /// What the menu and pushes call it: your name, else ``defaultLabel``.
  public var label: String {
    if let name, !name.isEmpty { return name }
    return defaultLabel
  }

  /// What it is called without a name of yours: the Mac's own name, else its address's first
  /// label (`studio.example.ts.net` → `studio`; an IP address, or a host starting with a dot, as it
  /// is).
  public var defaultLabel: String {
    if let host = machine?.host, !host.isEmpty { return host }
    guard let host = server.host(), !host.isEmpty else { return server.absoluteString }
    let isAddress = host.contains(":") || host.allSatisfy { $0.isNumber || $0 == "." }
    if isAddress { return host }
    let label = host.prefix { $0 != "." }
    return label.isEmpty ? host : String(label)
  }
}
