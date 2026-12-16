import BeagleAPI
import Foundation
import Testing

@testable import BeaglePairing

/// What the menu and pushes call a Mac.
struct MacTests {
  func mac(_ server: String, name: String? = nil, host: String? = nil) throws -> Mac {
    Mac(
      id: "a", name: name, server: try #require(URL(string: server)),
      machine: host.map { ServerMachine(id: "m", host: $0) })
  }

  @Test func yourNameComesFirst() throws {
    #expect(
      try mac("https://studio.example.ts.net:8787", name: "Desk", host: "Studio").label == "Desk")
  }

  @Test func thenTheMacsOwnName() throws {
    #expect(try mac("https://studio.example.ts.net:8787", host: "Studio").label == "Studio")
    #expect(
      try mac("https://studio.example.ts.net:8787", name: "", host: "Studio").label == "Studio")
  }

  @Test func thenTheAddressesFirstLabel() throws {
    #expect(try mac("https://studio.example.ts.net:8787").label == "studio")
    #expect(try mac("https://100.64.0.7:8787").label == "100.64.0.7")
    #expect(try mac("http://[::1]:8787").label.contains(":"))
  }

  @Test func eachMacHasItsOwnTokenAccount() throws {
    #expect(try mac("https://a.example.ts.net").tokenAccount == "beagle-serve-token.a")
  }
}
