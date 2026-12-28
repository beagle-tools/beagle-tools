import BeagleTestSupport
import Foundation
import Testing

@testable import BeagleAPI

/// Every ``APIError`` reads as a sentence the person holding the phone can act on.
struct APIErrorTests {
  let stub = StubServer()

  @Test func decodingAndNonHTTPAnswersSaySo() {
    let decoding = APIError.decoding("missing `api`").localizedDescription
    #expect(decoding.contains("missing `api`"))
    #expect(decoding.contains("Update the app or beagle"))
    #expect(APIError.badResponse.localizedDescription == "The server's answer wasn't HTTP.")
  }

  @Test func anEmptyErrorBodyFallsBackToTheStatusText() {
    let error = APIError.from(status: 503, body: Data())
    #expect(
      error
        == .server(
          status: 503, code: nil, message: HTTPURLResponse.localizedString(forStatusCode: 503)))
    #expect(error.localizedDescription.hasPrefix("The server answered 503: "))
    #expect(error.featureOff == nil)
  }

  @Test func aBodyThatIsNotTextFallsBackToTheStatusText() {
    let error = APIError.from(status: 502, body: Data([0xff, 0xfe]))
    #expect(
      error
        == .server(
          status: 502, code: nil, message: HTTPURLResponse.localizedString(forStatusCode: 502)))
  }

  @Test(arguments: [
    (URLError.Code.notConnectedToInternet, "offline"),
    (.networkConnectionLost, "offline"),
    (.dataNotAllowed, "offline"),
    (.cannotFindHost, "Tailscale"),
    (.dnsLookupFailed, "Tailscale"),
    (.cannotConnectToHost, "refused the connection"),
    (.timedOut, "didn't answer in time"),
    (.secureConnectionFailed, "certificate"),
    (.serverCertificateUntrusted, "certificate"),
    (.serverCertificateHasBadDate, "certificate"),
    (.serverCertificateNotYetValid, "certificate"),
    (.serverCertificateHasUnknownRoot, "certificate"),
    (.clientCertificateRejected, "certificate"),
    (.appTransportSecurityRequiresSecureConnection, "https://"),
  ])
  func transportFailuresNameTheLikelyCause(code: URLError.Code, words: String) {
    #expect(APIError.transport(URLError(code)).localizedDescription.contains(words))
  }

  @Test func otherTransportFailuresUseTheSystemsWords() {
    let error = URLError(.badURL)
    #expect(APIError.transport(error).localizedDescription == error.localizedDescription)
  }

  @Test func aMissingNestedKeyNamesItsPath() async {
    stub.route { _ in
      .init(
        status: 200, body: Data(#"{"beagle":"1","api":1,"tools":[],"machine":{"id":"m"}}"#.utf8))
    }
    let error = await #expect(throws: APIError.self) { try await stub.api().version() }
    #expect(error == .decoding("missing `host` in `machine`"))
  }

  @Test func aMissingTopLevelKeyNamesOnlyTheKey() async {
    stub.route { _ in .init(status: 200, body: Data(#"{"api":1,"tools":[]}"#.utf8)) }
    let error = await #expect(throws: APIError.self) { try await stub.api().version() }
    #expect(error == .decoding("missing `beagle`"))
  }

  @Test func aWrongTypeNamesItsPath() async {
    stub.route { _ in .init(status: 200, body: Data(#"{"beagle":"1","api":1,"tools":[3]}"#.utf8)) }
    let error = await #expect(throws: APIError.self) { try await stub.api().version() }
    #expect(error == .decoding("unexpected value at `tools.0`"))
  }

  @Test func notJSONAtAllIsCorruptData() async {
    stub.route { _ in .init(status: 200, body: Data("<html>".utf8)) }
    let error = await #expect(throws: APIError.self) { try await stub.api().version() }
    guard case .decoding(let detail) = error else {
      Issue.record("unexpected \(String(describing: error))")
      return
    }
    #expect(!detail.isEmpty)
  }
}

/// The public memberwise initializers tests, previews and the demo server build values with.
struct ModelInitTests {
  @Test func valuesKeepWhatTheyWereGiven() {
    let machine = ServerMachine(id: "m1", host: "Studio")
    let version = ServerVersion(beagle: "0.9.0", api: 1, tools: ["scout"], machine: machine)
    #expect(version.beagle == "0.9.0")
    #expect(version.tools == ["scout"])
    #expect(version.machine == machine)

    let feature = FeatureList.Feature(
      id: "crew", name: "Crew", on: true, core: false, needs: ["scout"], uses: ["rex"],
      neededBy: [], summary: "Leads")
    #expect(feature.needs == ["scout"])
    #expect(feature.uses == ["rex"])
    #expect(feature.summary == "Leads")

    let document = NotificationDocument(settings: [:], catalog: [])
    #expect(document.settings.isEmpty)
    #expect(document.catalog.isEmpty)
  }
}
