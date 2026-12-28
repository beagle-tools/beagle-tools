import Foundation
import Security
import Testing

@testable import BeaglePairing

/// A fake Keychain: one service's items in memory, plus statuses to fail with.
final class FakeSecItems: @unchecked Sendable {
  /// The fake's state; every access holds the lock.
  private struct State {
    var items: [String: Data] = [:]
    var failure: OSStatus?
    var addFailure: OSStatus?
    var oddResult: CFTypeRef?
    var lastAdd: [String: Any] = [:]
  }
  private let lock = NSLock()
  private var state = State()

  /// Every call fails with this status.
  func fail(with status: OSStatus) { lock.withLock { state.failure = status } }
  /// Only `SecItemAdd` fails, with this status.
  func failAdd(with status: OSStatus) { lock.withLock { state.addFailure = status } }
  /// `SecItemCopyMatching` succeeds with this instead of data.
  func answer(_ result: CFTypeRef) { lock.withLock { state.oddResult = result } }
  /// The attributes the last `SecItemAdd` got.
  var lastAdd: [String: Any] { lock.withLock { state.lastAdd } }

  private static func account(_ query: [String: Any]) -> String {
    query[kSecAttrAccount as String] as? String ?? ""
  }

  var calls: Keychain.Calls {
    Keychain.Calls(
      copyMatching: { [self] query in
        lock.withLock {
          if let failure = state.failure { return (failure, nil) }
          if let odd = state.oddResult { return (errSecSuccess, odd) }
          guard let data = state.items[Self.account(query)] else {
            return (errSecItemNotFound, nil)
          }
          return (errSecSuccess, data as CFData)
        }
      },
      update: { [self] query, attributes in
        lock.withLock {
          if let failure = state.failure { return failure }
          let account = Self.account(query)
          guard state.items[account] != nil else { return errSecItemNotFound }
          state.items[account] = attributes[kSecValueData as String] as? Data
          return errSecSuccess
        }
      },
      add: { [self] attributes in
        lock.withLock {
          state.lastAdd = attributes
          if let failure = state.addFailure { return failure }
          state.items[Self.account(attributes)] = attributes[kSecValueData as String] as? Data
          return errSecSuccess
        }
      },
      delete: { [self] query in
        lock.withLock {
          if let failure = state.failure { return failure }
          let removed = state.items.removeValue(forKey: Self.account(query))
          return removed == nil ? errSecItemNotFound : errSecSuccess
        }
      })
  }
}

/// The Keychain's logic around the Security calls, against a fake (no real Keychain items).
struct KeychainTests {
  let items = FakeSecItems()
  var keychain: Keychain { Keychain(service: "dev.beagletools.tests", calls: items.calls) }

  @Test func theAppsKeychainUsesItsService() {
    #expect(Keychain(service: "dev.beagletools.beagle").service == "dev.beagletools.beagle")
  }

  @Test func aMissingItemIsNil() throws {
    #expect(try keychain.read("token") == nil)
  }

  @Test func writeAddsThenReplaces() throws {
    try keychain.write("one", for: "token")
    #expect(try keychain.read("token") == "one")
    #expect(
      items.lastAdd[kSecAttrAccessible as String] as? String
        == kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly as String)
    #expect(items.lastAdd[kSecAttrService as String] as? String == "dev.beagletools.tests")
    try keychain.write("two", for: "token")
    #expect(try keychain.read("token") == "two")
  }

  @Test func deleteRemovesAndAMissingItemIsFine() throws {
    try keychain.write("one", for: "token")
    try keychain.delete("token")
    #expect(try keychain.read("token") == nil)
    try keychain.delete("token")
  }

  @Test func aFailedCallThrowsItsStatus() {
    items.fail(with: errSecInteractionNotAllowed)
    let failure = Keychain.Failure(status: errSecInteractionNotAllowed)
    #expect(throws: failure) { try keychain.read("token") }
    #expect(throws: failure) { try keychain.write("x", for: "token") }
    #expect(throws: failure) { try keychain.delete("token") }
  }

  @Test func aFailedAddThrowsItsStatus() {
    items.failAdd(with: errSecDuplicateItem)
    #expect(throws: Keychain.Failure(status: errSecDuplicateItem)) {
      try keychain.write("x", for: "token")
    }
  }

  @Test func anItemThatIsNotDataIsAFailure() {
    items.answer("not data" as CFString)
    #expect(throws: Keychain.Failure(status: errSecSuccess)) { try keychain.read("token") }
  }

  @Test func failuresReadPlainly() {
    let message = Keychain.Failure(status: errSecInteractionNotAllowed).localizedDescription
    #expect(message.hasPrefix("Keychain error: "))
    #expect(message.count > "Keychain error: ".count)
  }

  @Test func aStatusTheSystemCantNameStillReads() {
    let message = Keychain.Failure(status: 987_654).localizedDescription
    #expect(message.hasPrefix("Keychain error: "))
    #expect(message.contains("987654"))
  }
}
