import BeagleAPI
import BeagleTestSupport
import Foundation
import Testing

@testable import BeaglePairing

struct PairingLinkTests {
  let token = StubServer.token

  @Test func parsesTheLinkBeagleServePairPrints() throws {
    let link = try PairingLink.parse(
      "beagle://pair?url=https%3A%2F%2Fmac.example.ts.net%3A\(StubServer.port)&token=\(token)")
    #expect(link.server.absoluteString == "https://mac.example.ts.net:\(StubServer.port)")
    #expect(link.token == token)
    #expect(link.displayName == "mac.example.ts.net:\(StubServer.port)")
  }

  @Test func toleratesWhitespaceCaseAndParameterOrder() throws {
    let link = try PairingLink.parse(
      "  BEAGLE://PAIR?token=\(token.uppercased())&url=https%3A%2F%2Fmac.example.ts.net%3A\(StubServer.port)\n"
    )
    #expect(link.token == token)
    #expect(link.server.host() == "mac.example.ts.net")
  }

  @Test func acceptsAnUnencodedURLValue() throws {
    let link = try PairingLink.parse(
      "beagle://pair?url=https://mac.example.ts.net:\(StubServer.port)/&token=\(token)")
    #expect(link.server.absoluteString == "https://mac.example.ts.net:\(StubServer.port)")
  }

  @Test(arguments: [
    ("https://example.com", PairingLink.Problem.notAPairingLink),
    ("beagle://other?url=x&token=y", .notAPairingLink),
    ("not a link", .notAPairingLink),
    ("beagle://pair?token=\(StubServer.token)", .missingServer),
    ("beagle://pair?url=https%3A%2F%2Fmac.example.ts.net%3A\(StubServer.port)", .missingToken),
    (
      "beagle://pair?url=https%3A%2F%2Fmac.example.ts.net%3A\(StubServer.port)&token=abc", .badToken
    ),
    (
      "beagle://pair?url=http%3A%2F%2Fmac.example.ts.net%3A\(StubServer.port)&token=\(StubServer.token)",
      .insecureServer
    ),
  ])
  func rejectsBadLinks(text: String, problem: PairingLink.Problem) {
    #expect(throws: problem) { try PairingLink.parse(text) }
  }

  @Test func manualEntryValidatesTheServer() throws {
    #expect(
      throws: PairingLink.Problem.badServer("https://mac.example.ts.net:\(StubServer.port)/v1")
    ) {
      try PairingLink(server: "https://mac.example.ts.net:\(StubServer.port)/v1", token: token)
    }
    #expect(throws: PairingLink.Problem.badServer("mac.example.ts.net")) {
      try PairingLink(server: "mac.example.ts.net", token: token)
    }
    let typed = try PairingLink(
      server: " https://mac.example.ts.net:\(StubServer.port)/ ", token: " \(token) ")
    #expect(typed.server.absoluteString == "https://mac.example.ts.net:\(StubServer.port)")
  }

  @Test func plainHTTPOnlyOnLoopback() throws {
    let local = try PairingLink(server: "http://127.0.0.1:\(StubServer.port)", token: token)
    #expect(local.server.scheme == "http")
    #expect(throws: PairingLink.Problem.insecureServer) {
      try PairingLink(server: "http://192.168.1.20:\(StubServer.port)", token: token)
    }
  }

  @Test func problemsReadPlainly() {
    #expect(PairingLink.Problem.notAPairingLink.localizedDescription.contains("beagle serve pair"))
  }
}
