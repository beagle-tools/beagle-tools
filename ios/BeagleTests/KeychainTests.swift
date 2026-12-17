import BeaglePairing
import Foundation
import Testing

/// BeagleKit's Keychain against the real iOS Keychain.
///
/// Runs here because the app hosts these tests; a package test bundle has no Keychain access.
struct KeychainTests {
  let keychain = Keychain(service: "dev.beagletools.beagle.tests.\(UUID().uuidString)")

  @Test func overwritesReadsAndDeletes() throws {
    defer { try? keychain.delete("test") }
    #expect(try keychain.read("test") == nil)
    try keychain.write("one", for: "test")
    try keychain.write("two", for: "test")
    #expect(try keychain.read("test") == "two")
    try keychain.delete("test")
    try keychain.delete("test")
    #expect(try keychain.read("test") == nil)
  }

  @Test @MainActor func aPairingMigratesAndSurvivesARestartThroughTheKeychain() throws {
    let suite = "dev.beagletools.beagle.tests.\(UUID().uuidString)"
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer {
      defaults.removeObject(forKey: Pairing.macsKey)
      defaults.removeObject(forKey: Pairing.selectedKey)
    }
    let link = try PairingLink(
      server: "https://mac.example.ts.net:4443", token: String(repeating: "ab", count: 32))
    try keychain.write(link.token, for: Pairing.legacyTokenAccount)
    defaults.set(link.server.absoluteString, forKey: Pairing.legacyServerKey)

    let migrated = Pairing(tool: "scout", secrets: keychain, defaults: defaults)
    let mac = try #require(migrated.selected)
    defer { try? keychain.delete(mac.tokenAccount) }
    #expect(migrated.current == link)
    #expect(try keychain.read(Pairing.legacyTokenAccount) == nil)
    #expect(Pairing(tool: "scout", secrets: keychain, defaults: defaults).current == link)
  }
}
