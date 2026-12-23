import BeagleAPI
import BeaglePairing
import BeagleTestSupport
import Foundation
import SwiftUI
import Testing

@testable import BeagleUI

/// The pair screen: paste a link, or type a server and token, or scan.
@MainActor
struct PairViewTests {
  let stub = StubServer()
  let defaults: UserDefaults

  init() throws {
    defaults = try #require(UserDefaults(suiteName: "dev.beagletools.tests.pair.\(UUID())"))
    stub.serve([
      "/v1/health": Data(#"{"ok":true}"#.utf8),
      "/v1/version": Data(#"{"beagle":"1.0.0","api":1,"tools":["scout"]}"#.utf8),
    ])
  }

  func pairing() -> Pairing {
    Pairing(tool: "scout", secrets: MemorySecretStore(), defaults: defaults, session: stub.session)
  }

  var link: String {
    let server = stub.server.absoluteString.addingPercentEncoding(
      withAllowedCharacters: .alphanumerics)
    return "beagle://pair?url=\(server ?? "")&token=\(StubServer.token)"
  }

  @Test func aLinkThatOpenedTheAppPairsWithOneTap() async {
    let pairing = pairing()
    let screen = Screen(PairView(initialLink: link).environment(pairing))
    await screen.settle()
    #expect(screen.shows("Scanning needs the camera. Paste the link instead."))
    await screen.tap("pair.submit")
    await screen.settle(until: { pairing.current != nil })
    #expect(!screen.shows("pair.problem"))
    await screen.tap("pair.cancel")
  }

  @Test func aBadLinkSaysWhy() async {
    let screen = Screen(PairView(initialLink: "nonsense", canScan: true).environment(pairing()))
    await screen.settle()
    #expect(screen.shows("pair.scan"))
    await screen.tap("pair.submit")
    await screen.settle(until: { screen.shows("pair.problem") })
    #expect(screen.label("pair.problem")?.contains("isn't a pairing link") == true)
    await screen.tap("pair.scan")
    await screen.close()
  }

  @Test func typedServerAndTokenPair() async {
    let pairing = pairing()
    let form = PairForm()
    #expect(!form.canSubmit)
    form.server = stub.server.absoluteString
    #expect(!form.canSubmit)
    form.token = StubServer.token
    #expect(form.canSubmit)
    #expect(await form.pair(with: pairing))
    #expect(pairing.current?.server == stub.server)
    #expect(!form.working)
  }

  @Test func aScannedLinkPairsAndClosesTheCamera() async {
    let pairing = pairing()
    let form = PairForm()
    form.scanning = true
    #expect(await form.pair(with: pairing, scanned: link))
    #expect(!form.scanning)
    #expect(form.link == link)
    #expect(form.problem == nil)
  }

  @Test func aLinkAlreadyEnteredIsKept() {
    let form = PairForm()
    form.link = "typed"
    form.start(with: "from a link")
    #expect(form.link == "typed")
  }

  @Test func aRefusedServerSaysWhy() async {
    stub.route { _ in .init(status: 401, body: Data()) }
    let form = PairForm()
    form.link = link
    #expect(!(await form.pair(with: pairing())))
    #expect(form.problem?.contains("Pair again") == true)
  }
}

/// The camera sheet, without a camera.
@MainActor
struct ScannerTests {
  @Test func theFirstReadableCodeIsReportedOnce() {
    var scanned: [String] = []
    let coordinator = QRScanner(onScan: { scanned.append($0) }).makeCoordinator()
    #expect(!coordinator.report([]))
    #expect(!coordinator.report([nil]))
    #expect(coordinator.report([nil, "beagle://pair?a", "beagle://pair?b"]))
    #expect(!coordinator.report(["beagle://pair?c"]))
    #expect(scanned == ["beagle://pair?a"])
  }

  @Test func theSheetHasACloseButton() async {
    let screen = Screen(ScannerSheet { _ in })
    await screen.settle()
    await screen.tap("scanner.close")
    await screen.close()
  }
}
