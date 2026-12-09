import Foundation
import Testing

@testable import Beagle

/// `beagle://server-mode/extend`, the link server mode's "ends in 15 min" push carries.
struct HomeLinkTests {
  @Test func theExtendLinkOpensTheSheet() throws {
    #expect(HomeView.opensExtendSheet(try #require(URL(string: "beagle://server-mode/extend"))))
    #expect(HomeView.opensExtendSheet(try #require(URL(string: "BEAGLE://Server-Mode/extend"))))
  }

  @Test func otherLinksDont() throws {
    for link in [
      "beagle://server-mode", "beagle://server-mode/extend/2", "beagle://server-mode/stop",
      "beagle://scout/extend", "https://server-mode/extend",
    ] {
      #expect(!HomeView.opensExtendSheet(try #require(URL(string: link))), "\(link)")
    }
  }

  @MainActor
  @Test func noToolClaimsIt() throws {
    #expect(Tools.path(for: try #require(URL(string: "beagle://server-mode/extend"))) == nil)
  }
}
