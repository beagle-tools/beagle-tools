import BeagleAPI
import BeagleTestSupport
import Foundation
import Testing

@testable import Beagle

/// The rex endpoint (Beagle/Tools/Rex/API/RexAPI.swift) against the shape docs/serve-api.md gives
/// for `GET /v1/rex/events`.
///
/// Transport, auth and errors are tested in BeagleKit.
struct RexAPITests {
  let stub = StubServer()

  static let events = Data(
    #"""
    {"events":[
      {"id":"01JF2","time":"2026-12-08T14:05:00Z","kind":"blocked",
       "session":"session:01a251ad-b1ef-7c3c-80b1-efb0837c514b","session_name":"widgets-api",
       "tab":"agent","title":"Claude needs your permission","subtitle":"",
       "body":"Claude wants to run:\n  cargo test"},
      {"id":"01JF1","time":"2026-12-08T13:40:00Z","kind":"done",
       "session":"session:01a251ad-c2f0-7d4d-91c2-f0c1948d625c","session_name":"docs-site",
       "tab":"","title":"Claude is done","subtitle":"widgets","body":"Fixed two links."},
      {"id":"01JF0","time":"2026-12-08T13:00:00Z","kind":"idle_prompt",
       "session":"session:x","session_name":"x","tab":"","title":"","subtitle":"","body":""}
    ]}
    """#.utf8)

  @Test func decodesTheEventsNewestFirst() async throws {
    stub.serve(["/v1/rex/events": Self.events])
    let list = try await stub.api().rexEvents()

    #expect(list.events.map(\.id) == ["01JF2", "01JF1", "01JF0"])
    let first = list.events[0]
    #expect(first.kind == .blocked)
    #expect(first.session == "session:01a251ad-b1ef-7c3c-80b1-efb0837c514b")
    #expect(first.sessionName == "widgets-api")
    #expect(first.tab == "agent")
    #expect(first.body == "Claude wants to run:\n  cargo test")
    #expect(Timestamp.date(first.time) != nil)
    #expect(list.events[1].kind == .done)
    #expect(list.events[1].tab.isEmpty)
    // A kind from a newer server doesn't fail the list.
    #expect(list.events[2].kind == .unknown)
  }

  @Test func filtersBySessionOnTheServer() async throws {
    stub.route { request in
      #expect(request.url?.path() == "/v1/rex/events")
      let query = request.url.flatMap { URLComponents(url: $0, resolvingAgainstBaseURL: false) }
      #expect(query?.queryItems == [URLQueryItem(name: "session", value: "session:01a2")])
      return .init(status: 200, body: Data(#"{"events":[]}"#.utf8))
    }
    #expect(try await stub.api().rexEvents(session: "session:01a2").events.isEmpty)
  }

  @Test func sendsNoQueryWithoutASession() async throws {
    stub.route { request in
      #expect(request.url?.query() == nil)
      return .init(status: 200, body: Data(#"{"events":[]}"#.utf8))
    }
    #expect(try await stub.api().rexEvents().events.isEmpty)
  }
}
