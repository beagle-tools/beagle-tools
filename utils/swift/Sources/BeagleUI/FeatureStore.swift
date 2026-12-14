import BeagleAPI
import BeaglePairing
import Foundation
import Observation

/// Which beagle tools are on on the paired Mac (`GET /v1/features`), and turning one on or off.
///
/// The Mac's list is the only truth: this keeps the last answer per paired Mac (in `defaults`,
/// so home doesn't flash hidden tools at launch) and every switch returns the whole new list.
/// Until the Mac has answered, and for an older Mac without feature switches, every tool is on.
@Observable @MainActor public final class FeatureStore {
  /// The last list per Mac, keyed by its server URL.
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
  public static let cacheKey = "features.cache"

  /// A store for the paired Mac, starting from the lists cached in `defaults`.
  public init(pairing: Pairing, defaults: UserDefaults = .standard) {
    self.pairing = pairing
    self.defaults = defaults
    lists = Self.cached(defaults.data(forKey: Self.cacheKey))
  }

  /// The paired Mac's last list; nil before it first answered (or before pairing).
  public var list: FeatureList? {
    pairing.current.flatMap { lists[$0.server.absoluteString] }
  }

  /// Whether tool `id` is on; anything unknown is on.
  public func isOn(_ id: String) -> Bool { list?.isOn(id) ?? true }

  /// Reads `GET /v1/features` from the paired Mac.
  public func refresh() async {
    guard let api = pairing.api else { return }
    switch await Remote<FeatureList>.fetch({ try await api.features() }) {
    case .success(let list):
      keep(list, for: api.server)
    case .failure(let failure):
      unreachable = Self.isUnreachable(failure)
      error = unreachable ? nil : failure.localizedDescription
    case nil:
      break
    }
  }

  /// What turning `id` off would do (a dry run); nothing changes.
  public func dryRun(off id: String) async throws -> FeatureChange {
    try await api().setFeature(id, on: false, dryRun: true)
  }

  /// Turns `id` on or off on the Mac and keeps the list it answers with.
  ///
  /// `force` turns it off though work is live. A refusal throws `APIError.server(409, …)`.
  @discardableResult
  public func turn(_ id: String, on: Bool, force: Bool = false) async throws -> FeatureChange {
    let api = try api()
    switching = id
    defer { switching = nil }
    let change = try await api.setFeature(id, on: on, force: force)
    keep(change.list, for: api.server)
    return change
  }

  private func api() throws -> BeagleAPI {
    guard let api = pairing.api else { throw NotPaired() }
    return api
  }

  private func keep(_ list: FeatureList, for server: URL) {
    unreachable = false
    error = nil
    lists[server.absoluteString] = list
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
