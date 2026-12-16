import BeagleAPI
import BeaglePairing
import Foundation
import Observation

/// Which beagle tools are on on the paired Mac (`GET /v1/features`), and turning one on or off.
///
/// The Mac's list is the only truth: this keeps the last answer per paired Mac, by Mac id (in
/// `defaults`, so home doesn't flash hidden tools at launch) and every switch returns the whole new list.
/// Until the Mac has answered, and for an older Mac without feature switches, every tool is on.
@Observable @MainActor public final class FeatureStore {
  /// The last list per Mac, keyed by its id.
  private var lists: [String: FeatureList]
  /// The last refresh couldn't reach the Mac (the cached list still shows).
  public private(set) var unreachable = false
  /// The last refresh's error other than an unreachable Mac, cleared by the next success.
  public private(set) var error: String?
  /// The tool being switched right now (a switch can take minutes).
  public private(set) var switching: String?

  @ObservationIgnored private let pairing: Pairing
  @ObservationIgnored private let defaults: UserDefaults

  /// The UserDefaults key holding the cached lists.
  public static let cacheKey = "features.byMac"
  /// Before multi-Mac: the lists keyed by server URL (dropped on launch; the next refresh refills).
  public static let legacyCacheKey = "features.cache"

  /// A store for the paired Mac, starting from the lists cached in `defaults`.
  public init(pairing: Pairing, defaults: UserDefaults = .standard) {
    self.pairing = pairing
    self.defaults = defaults
    lists = Self.cached(defaults.data(forKey: Self.cacheKey))
    defaults.removeObject(forKey: Self.legacyCacheKey)
  }

  /// The selected Mac's last list; nil before it first answered (or before pairing).
  public var list: FeatureList? {
    pairing.selectedID.flatMap { lists[$0] }
  }

  /// Whether tool `id` is on; anything unknown is on.
  public func isOn(_ id: String) -> Bool { list?.isOn(id) ?? true }

  /// Reads `GET /v1/features` from the selected Mac.
  public func refresh() async {
    guard let mac = pairing.selected, let api = pairing.api(for: mac) else { return }
    switch await Remote<FeatureList>.fetch({ try await api.features() }) {
    case .success(let list):
      keep(list, for: mac.id)
    case .failure(let failure):
      unreachable = Self.isUnreachable(failure)
      error = unreachable ? nil : failure.localizedDescription
    case nil:
      break
    }
  }

  /// What turning `id` off would do (a dry run); nothing changes.
  public func dryRun(off id: String) async throws -> FeatureChange {
    try await selected().api.setFeature(id, on: false, dryRun: true)
  }

  /// Turns `id` on or off on the Mac and keeps the list it answers with.
  ///
  /// `force` turns it off though work is live. A refusal throws `APIError.server(409, …)`.
  @discardableResult
  public func turn(_ id: String, on: Bool, force: Bool = false) async throws -> FeatureChange {
    let (mac, api) = try selected()
    switching = id
    defer { switching = nil }
    let change = try await api.setFeature(id, on: on, force: force)
    keep(change.list, for: mac)
    return change
  }

  /// The selected Mac's id and a client for it.
  private func selected() throws -> (mac: String, api: BeagleAPI) {
    guard let mac = pairing.selected, let api = pairing.api(for: mac) else { throw NotPaired() }
    return (mac.id, api)
  }

  private func keep(_ list: FeatureList, for mac: String) {
    unreachable = false
    error = nil
    lists[mac] = list
    if let data = try? JSONEncoder().encode(lists) {
      defaults.set(data, forKey: Self.cacheKey)
    }
  }

  /// The cached lists in `data`; none when missing or unreadable.
  nonisolated static func cached(_ data: Data?) -> [String: FeatureList] {
    guard let data, let lists = try? JSONDecoder().decode([String: FeatureList].self, from: data)
    else { return [:] }
    return lists
  }

  /// Whether `error` means the Mac didn't answer at all (no HTTP answer).
  nonisolated static func isUnreachable(_ error: Error) -> Bool {
    if case APIError.transport = error { return true }
    return false
  }

  /// A switch asked for before pairing.
  struct NotPaired: LocalizedError {
    var errorDescription: String? { "Pair with `beagle serve` on your Mac first." }
  }
}
