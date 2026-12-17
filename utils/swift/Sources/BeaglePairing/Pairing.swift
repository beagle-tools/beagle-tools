import BeagleAPI
import Foundation
import Observation

/// The Macs an app is paired with and the one it shows (docs/multi-mac.md): the list in
/// UserDefaults, each Mac's token in the Keychain.
///
/// Pairing checks the server before saving anything.
@MainActor
@Observable
public final class Pairing {
  /// Every paired Mac, in the order they were paired.
  public private(set) var macs: [Mac] = []
  /// The id of the Mac the app shows; nil before pairing.
  public private(set) var selectedID: String?
  /// Each Mac's token, by Mac id.
  private var tokens: [String: String] = [:]

  /// The tool the app shows; pairing refuses a server that doesn't serve it.
  public let tool: String

  @ObservationIgnored private let secrets: any SecretStore
  @ObservationIgnored private let defaults: UserDefaults
  @ObservationIgnored private let session: URLSession

  /// The UserDefaults key holding the list of Macs (JSON, no tokens).
  public static let macsKey = "pairing.macs"
  /// The UserDefaults key holding the selected Mac's id.
  public static let selectedKey = "pairing.selected"
  /// Before multi-Mac: the UserDefaults key holding the one server URL (migrated on launch).
  public static let legacyServerKey = "pairing.server"
  /// Before multi-Mac: the Keychain account holding the one token (migrated on launch).
  public static let legacyTokenAccount = "beagle-serve-token"

  /// Why a reachable server with a good token was still refused.
  public enum Problem: Error, Equatable, LocalizedError {
    /// The server speaks a different API version.
    case unsupportedAPI(Int)
    /// The server doesn't serve this app's tool.
    case toolNotServed(String)

    /// A message for the person holding the phone.
    public var errorDescription: String? {
      switch self {
      case .unsupportedAPI(let api):
        return "This server speaks API v\(api); this app needs v\(BeagleAPI.apiVersion). "
          + "Update the app or beagle."
      case .toolNotServed(let tool):
        return "This server doesn't serve \(tool)."
      }
    }
  }

  /// Loads the saved Macs for `tool` from `secrets` (the Keychain in an app) and `defaults`,
  /// moving a pairing saved before multi-Mac into the list first.
  public init(
    tool: String,
    secrets: any SecretStore,
    defaults: UserDefaults = .standard,
    session: URLSession = .shared
  ) {
    self.tool = tool
    self.secrets = secrets
    self.defaults = defaults
    self.session = session
    if let data = defaults.data(forKey: Self.macsKey),
      let saved = try? JSONDecoder().decode([Mac].self, from: data)
    {
      for mac in saved {
        switch Result(catching: { try secrets.read(mac.tokenAccount) }) {
        case .success(let token?):
          macs.append(mac)
          tokens[mac.id] = token
        case .success(nil):
          continue  // Its token is gone: it is no longer paired.
        case .failure:
          // The Keychain couldn't be read just now (say, before the first unlock): keep the Mac,
          // without a token until ``reloadTokens()`` reads it, so no save can drop it.
          macs.append(mac)
        }
      }
      let selected = defaults.string(forKey: Self.selectedKey)
      selectedID = macs.contains { $0.id == selected } ? selected : macs.first?.id
    } else {
      migrate()
    }
  }

  /// Already paired with `links`, the first selected, saving nothing: for previews and demos.
  ///
  /// Each link's Mac is named by its `names` entry, if any.
  public init(
    tool: String, preview links: [PairingLink], names: [String?] = [], session: URLSession
  ) {
    self.tool = tool
    self.secrets = MemorySecretStore()
    self.defaults = UserDefaults(suiteName: "dev.beagletools.preview") ?? .standard
    self.session = session
    for (index, link) in links.enumerated() {
      let id = "preview-\(index)"
      let name = index < names.count ? names[index] : nil
      macs.append(Mac(id: id, name: name, server: link.server))
      tokens[id] = link.token
    }
    selectedID = macs.first?.id
  }

  /// Already paired with `link`, saving nothing: for previews and demo servers.
  public convenience init(tool: String, preview link: PairingLink, session: URLSession) {
    self.init(tool: tool, preview: [link], session: session)
  }

  /// The Mac the app shows; nil before pairing.
  public var selected: Mac? { macs.first { $0.id == selectedID } }

  /// The selected Mac's server and token, or `nil` before pairing.
  public var current: PairingLink? { selected.flatMap(link) }

  /// A client for the selected Mac, or `nil` before pairing.
  public var api: BeagleAPI? { selected.flatMap(api(for:)) }

  /// The server and token of `mac`, or nil if it has no token.
  public func link(for mac: Mac) -> PairingLink? {
    tokens[mac.id].flatMap { try? PairingLink(server: mac.server.absoluteString, token: $0) }
  }

  /// A client for Mac `mac`, or nil if it has no token.
  public func api(for mac: Mac) -> BeagleAPI? {
    link(for: mac).map { BeagleAPI(server: $0.server, token: $0.token, session: session) }
  }

  /// The paired Mac whose `/v1/version` said it is machine `id`, if any.
  public func mac(machine id: String) -> Mac? { macs.first { $0.machine?.id == id } }

  /// Checks the server answers (`/v1/health`, no token) and accepts the token (`/v1/version`, API
  /// v1, serving ``tool``), then saves it and shows it.
  ///
  /// A Mac already paired (the same machine, or the same address from an older `beagle serve`)
  /// gets the new address and token and keeps its name; anything else is added. Nothing is saved
  /// on failure.
  @discardableResult
  public func pair(_ link: PairingLink) async throws -> ServerVersion {
    let probe = BeagleAPI(server: link.server, token: link.token, session: session)
    _ = try await probe.health()
    let version = try await probe.version()
    guard version.api == BeagleAPI.apiVersion else { throw Problem.unsupportedAPI(version.api) }
    guard version.tools.contains(tool) else { throw Problem.toolNotServed(tool) }
    let known = macs.firstIndex { mac in
      if let id = version.machine?.id, let machine = mac.machine { return machine.id == id }
      return mac.server == link.server
    }
    var mac = known.map { macs[$0] } ?? Mac(id: UUID().uuidString.lowercased(), server: link.server)
    mac.server = link.server
    mac.machine = version.machine ?? mac.machine
    try secrets.write(link.token, for: mac.tokenAccount)
    tokens[mac.id] = link.token
    if let known { macs[known] = mac } else { macs.append(mac) }
    selectedID = mac.id
    save()
    return version
  }

  /// Shows Mac `id`; an unknown id changes nothing.
  public func select(_ id: String) {
    guard macs.contains(where: { $0.id == id }) else { return }
    selectedID = id
    save()
  }

  /// Names Mac `id`; a blank name goes back to the default label.
  public func rename(_ id: String, to name: String?) {
    guard let index = macs.firstIndex(where: { $0.id == id }) else { return }
    let trimmed = name?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
    macs[index].name = trimmed.isEmpty ? nil : String(trimmed.prefix(64))
    save()
  }

  /// Forgets Mac `id` and deletes its token; the first other Mac is shown if it was selected.
  ///
  /// Unregister push with it first (`Push.forget`), while its token still works.
  public func remove(_ id: String) throws {
    guard let mac = macs.first(where: { $0.id == id }) else { return }
    try secrets.delete(mac.tokenAccount)
    tokens[id] = nil
    macs.removeAll { $0.id == id }
    if selectedID == id { selectedID = macs.first?.id }
    save()
  }

  /// Forgets the selected Mac and deletes its token.
  public func unpair() throws {
    if let selectedID { try remove(selectedID) }
  }

  /// Reads again the tokens the Keychain couldn't give at launch.
  public func reloadTokens() {
    for mac in macs where tokens[mac.id] == nil {
      if let token = try? secrets.read(mac.tokenAccount) { tokens[mac.id] = token }
    }
  }

  /// Asks every Mac which machine it is (`/v1/version`).
  ///
  /// Fills in Macs paired before their `beagle serve` said so, and picks up a changed name.
  /// Best effort: a Mac that doesn't answer keeps what it had. Saves only when one changed.
  public func refreshMachines() async {
    reloadTokens()
    var changed = false
    for mac in macs {
      guard let api = api(for: mac), let machine = try? await api.version().machine,
        machine != mac.machine, let index = macs.firstIndex(where: { $0.id == mac.id })
      else { continue }
      macs[index].machine = machine
      changed = true
    }
    if changed { save() }
  }

  private func save() {
    if let data = try? JSONEncoder().encode(macs) { defaults.set(data, forKey: Self.macsKey) }
    defaults.set(selectedID, forKey: Self.selectedKey)
  }

  /// Moves a pairing saved before multi-Mac (one server, one token) into the list.
  ///
  /// The old pairing is deleted only after its token is under the new Mac's account, so a
  /// failed Keychain write leaves it to try again next launch (it still shows meanwhile).
  private func migrate() {
    guard let server = defaults.string(forKey: Self.legacyServerKey),
      let token = try? secrets.read(Self.legacyTokenAccount),
      let link = try? PairingLink(server: server, token: token)
    else { return }
    let mac = Mac(id: UUID().uuidString.lowercased(), server: link.server)
    macs = [mac]
    tokens[mac.id] = link.token
    selectedID = mac.id
    guard (try? secrets.write(link.token, for: mac.tokenAccount)) != nil else { return }
    save()
    try? secrets.delete(Self.legacyTokenAccount)
    defaults.removeObject(forKey: Self.legacyServerKey)
  }
}
