import BeagleAPI
import BeagleTestSupport
import Foundation
import Testing

@testable import BeaglePairing

/// Why pairing refuses a server, and re-pairing a Mac from an older `beagle serve`.
@MainActor
struct PairingProblemTests {
  @Test func refusalsReadPlainly() {
    let api = Pairing.Problem.unsupportedAPI(2).localizedDescription
    #expect(api.contains("API v2"))
    #expect(api.contains("needs v\(BeagleAPI.apiVersion)"))
    #expect(
      Pairing.Problem.toolNotServed("scout").localizedDescription
        == "This server doesn't serve scout.")
  }

  @Test func aBadServerNamesWhatWasTyped() {
    #expect(PairingLink.Problem.badServer("mac").localizedDescription.contains("“mac”"))
    for problem: PairingLink.Problem in [.missingServer, .insecureServer, .missingToken, .badToken]
    {
      #expect(problem.errorDescription?.isEmpty == false)
    }
  }

  @Test func theSameAddressFromAnOlderServeIsTheSameMac() async throws {
    let stub = StubServer()
    let suite = "dev.beagletools.beagle.tests.\(UUID().uuidString)"
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    stub.serve([
      "/v1/health": Data(#"{"ok":true}"#.utf8),
      "/v1/version": Data(#"{"beagle":"1.0.0","api":1,"tools":["scout"]}"#.utf8),
    ])
    let pairing = Pairing(
      tool: "scout", secrets: MemorySecretStore(), defaults: defaults, session: stub.session)
    try await pairing.pair(
      try PairingLink(server: stub.server.absoluteString, token: StubServer.token))
    let first = try #require(pairing.selected)
    let rotated = String(repeating: "ab", count: 32)
    try await pairing.pair(try PairingLink(server: stub.server.absoluteString, token: rotated))
    #expect(pairing.macs.map(\.id) == [first.id])
    #expect(pairing.current?.token == rotated)
  }

  @Test func aLinkWithNoQueryIsMissingItsServer() {
    #expect(throws: PairingLink.Problem.missingServer) { try PairingLink.parse("beagle://pair") }
  }

  @Test func anAddressWithoutAPortShowsJustTheHost() throws {
    let link = try PairingLink(server: "https://mac.example.ts.net", token: StubServer.token)
    #expect(link.displayName == "mac.example.ts.net")
  }

  @Test func aHostThatStartsWithADotIsShownWhole() throws {
    let mac = Mac(id: "a", server: try #require(URL(string: "https://.studio:4443")))
    #expect(mac.defaultLabel == ".studio")
  }

  @Test func previewMacsTakeTheirNamesInOrder() throws {
    let stub = StubServer()
    let one = try PairingLink(server: stub.server.absoluteString, token: StubServer.token)
    let two = try PairingLink(
      server: "https://two.example.ts.net:\(StubServer.port)", token: StubServer.token)
    let pairing = Pairing(
      tool: "scout", preview: [one, two], names: ["Desk"], session: stub.session)
    #expect(pairing.macs.map(\.label) == ["Desk", "two"])
  }

  @Test func renamingToNothingGoesBackToTheDefaultLabel() throws {
    let stub = StubServer()
    let link = try PairingLink(server: stub.server.absoluteString, token: StubServer.token)
    let pairing = Pairing(tool: "scout", preview: [link], names: ["Desk"], session: stub.session)
    pairing.rename("preview-0", to: nil)
    #expect(pairing.selected?.name == nil)
  }
}
