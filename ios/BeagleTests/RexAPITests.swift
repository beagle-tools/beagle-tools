import BeagleAPI
import BeagleTestSupport
import Foundation
import Testing

@testable import Beagle

/// The rex endpoints (Beagle/Tools/Rex/API/RexAPI.swift) against the shapes docs/serve-api.md
/// gives for `GET /v1/rex/sessions` and `POST /v1/rex/sessions/<id>/open`.
///
/// Transport, auth and errors are tested in BeagleKit.
struct RexAPITests {
  let stub = StubServer()
  let session = "session:01a251ad-b1ef-7c3c-80b1-efb0837c514b"

  static let sessions = Data(
    #"""
    {"sessions":[
      {"session":"session:01a251ad-b1ef-7c3c-80b1-efb0837c514b","session_name":"widgets-api",
       "tab":"agent","state":"blocked","time":"2026-12-08T14:05:00Z",
       "title":"Claude needs your permission","subtitle":"",
       "body":"Claude wants to run:\n  cargo test\n"},
      {"session":"session:01a251ad-c2f0-7d4d-91c2-f0c1948d625c","session_name":"docs-site",
       "tab":"","state":"done","time":"2026-12-08T13:40:00Z","title":"Claude is done",
       "subtitle":"widgets","body":"Fixed two links."},
      {"session":"session:x","session_name":"","tab":"","state":"idle_prompt",
       "time":"2026-12-08T13:00:00Z","title":"","subtitle":"","body":"  "}
    ]}
    """#.utf8)

  @Test func decodesTheSessionsNewestFirst() async throws {
    stub.serve(["/v1/rex/sessions": Self.sessions])
    let list = try await stub.api().rexSessions()

    #expect(
      list.sessions.map(\.id) == [
        session, "session:01a251ad-c2f0-7d4d-91c2-f0c1948d625c", "session:x",
      ])
    let first = list.sessions[0]
    #expect(first.state == .blocked)
    #expect(first.sessionName == "widgets-api")
    #expect(first.displayName == "widgets-api")
    #expect(first.tab == "agent")
    #expect(first.lastMessage == "Claude wants to run:\n  cargo test")
    #expect(Timestamp.date(first.time) != nil)
    #expect(list.sessions[1].state == .done)
    #expect(list.sessions[1].tab.isEmpty)
    // A state from a newer server doesn't fail the list; a nameless session shows its id.
    let last = list.sessions[2]
    #expect(last.state == .unknown)
    #expect(last.displayName == "session:x")
    #expect(last.lastMessage == nil)
  }

  @Test func decodesNoSessions() async throws {
    stub.serve(["/v1/rex/sessions": Data(#"{"sessions":[]}"#.utf8)])
    #expect(try await stub.api().rexSessions().sessions.isEmpty)
  }

  @Test func opensASessionWithAnAuthorizedPost() async throws {
    stub.route { request in
      #expect(request.httpMethod == "POST")
      #expect(request.url?.path(percentEncoded: false) == "/v1/rex/sessions/\(session)/open")
      #expect(request.url?.query() == nil)
      #expect(request.value(forHTTPHeaderField: "Authorization") == "Bearer \(StubServer.token)")
      #expect(request.httpBody == nil && request.httpBodyStream == nil)
      return .init(status: 202, body: Data(#"{"queued":true}"#.utf8))
    }
    #expect(try await stub.api().openRexSession(session).queued)
  }

  @Test func percentEncodesTheSessionId() async throws {
    stub.route { request in
      // One path segment however odd the id; the server decodes it.
      #expect(request.url?.path() == "/v1/rex/sessions/a%20b%3Fc%25/open")
      return .init(status: 202, body: Data(#"{"queued":true}"#.utf8))
    }
    try await stub.api().openRexSession("a b?c%")
  }

  @Test func askAnswersFalseWhenTheMacRefuses() async {
    stub.route { _ in
      .init(
        status: 404,
        body: Data(#"{"error":{"code":"not_found","message":"no rex session"}}"#.utf8))
    }
    #expect(await RexOpener.ask(stub.api(), toOpen: session) == false)
  }

  @Test func askAnswersTrueWhenTheMacQueuesIt() async {
    stub.route { _ in .init(status: 202, body: Data(#"{"queued":true}"#.utf8)) }
    #expect(await RexOpener.ask(stub.api(), toOpen: session))
  }

  @Test func theRexAppURLLaunchesRex() {
    #expect(RexOpener.app.absoluteString == "rex://")
  }
}
