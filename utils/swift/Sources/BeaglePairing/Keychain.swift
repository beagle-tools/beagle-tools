import Foundation
import Security

/// Small wrapper over the iOS Keychain for string secrets (generic passwords).
///
/// Items stay on this device and are readable after its first unlock.
public struct Keychain: SecretStore {
  /// The Keychain service the items are filed under.
  public let service: String

  /// The Security calls it makes: ``Calls/system`` in apps, fakes in tests.
  let calls: Calls

  /// A Keychain for `service`, e.g. the app's bundle ID.
  public init(service: String) { self.init(service: service, calls: .system) }

  /// A Keychain for `service` that makes `calls` (fakes, in tests).
  init(service: String, calls: Calls) {
    self.service = service
    self.calls = calls
  }

  /// The four Security framework calls, so the logic around them is testable without a Keychain.
  struct Calls: Sendable {
    /// `SecItemCopyMatching`: the status and the result.
    var copyMatching: @Sendable (_ query: [String: Any]) -> (OSStatus, CFTypeRef?)
    /// `SecItemUpdate`.
    var update: @Sendable (_ query: [String: Any], _ attributes: [String: Any]) -> OSStatus
    /// `SecItemAdd`.
    var add: @Sendable (_ attributes: [String: Any]) -> OSStatus
    /// `SecItemDelete`.
    var delete: @Sendable (_ query: [String: Any]) -> OSStatus

    // coverage: excluded (real OS adapter). A package test bundle has no Keychain access; the
    // app's hosted tests (ios/BeagleTests/KeychainTests.swift) use the real one. One call per line.
    /// The real Keychain.
    static let system = Calls(
      copyMatching: { query in
        var result: CFTypeRef?
        return (SecItemCopyMatching(query as CFDictionary, &result), result)
      },
      update: { SecItemUpdate($0 as CFDictionary, $1 as CFDictionary) },
      add: { SecItemAdd($0 as CFDictionary, nil) },
      delete: { SecItemDelete($0 as CFDictionary) })
  }

  /// A Keychain call failed with `status`.
  public struct Failure: Error, Equatable, LocalizedError {
    /// The Security framework status code.
    public let status: OSStatus
    /// A message for the person holding the phone.
    public var errorDescription: String? {
      let reason = SecCopyErrorMessageString(status, nil) as String? ?? "status \(status)"
      return "Keychain error: \(reason)"
    }
  }

  private func query(_ account: String) -> [String: Any] {
    [
      kSecClass as String: kSecClassGenericPassword,
      kSecAttrService as String: service,
      kSecAttrAccount as String: account,
    ]
  }

  /// The value stored for `account`, or nil.
  public func read(_ account: String) throws -> String? {
    var q = query(account)
    q[kSecReturnData as String] = true
    q[kSecMatchLimit as String] = kSecMatchLimitOne
    let (status, result) = calls.copyMatching(q)
    if status == errSecItemNotFound { return nil }
    guard status == errSecSuccess, let data = result as? Data else { throw Failure(status: status) }
    return String(data: data, encoding: .utf8)
  }

  /// Stores `value` for `account`, replacing any old value.
  public func write(_ value: String, for account: String) throws {
    let data = Data(value.utf8)
    let update: [String: Any] = [kSecValueData as String: data]
    let status = calls.update(query(account), update)
    if status == errSecSuccess { return }
    guard status == errSecItemNotFound else { throw Failure(status: status) }
    var add = query(account)
    add[kSecValueData as String] = data
    add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
    let added = calls.add(add)
    guard added == errSecSuccess else { throw Failure(status: added) }
  }

  /// Removes the value stored for `account`; a missing one is fine.
  public func delete(_ account: String) throws {
    let status = calls.delete(query(account))
    guard status == errSecSuccess || status == errSecItemNotFound else {
      throw Failure(status: status)
    }
  }
}
