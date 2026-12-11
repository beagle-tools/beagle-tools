import Foundation
import SwiftUI
import Testing

@testable import Beagle

/// The home screen's list of tools.
@MainActor
struct ToolsTests {
  @Test func scoutComesFirst() throws {
    #expect(try #require(Tools.all.first).id == "scout")
  }

  @Test func listsEveryBeagleToolOnce() {
    // The `beagle` subcommands that are tools (beagle/src/tools.rs, without serve), plus rex,
    // which `beagle serve` pushes for (docs/serve-push.md) without a subcommand of its own.
    let ids = Tools.all.map(\.id)
    #expect(Set(ids) == ["scout", "rex", "recap", "standup", "rca", "tandem", "agent", "sandbox"])
    #expect(Set(ids).count == ids.count)
  }

  @Test func everyToolIsNamedAndDrawnAsItsPushes() throws {
    // Every tool has screens now; each opens a link to itself (its list or first screen).
    for tool in Tools.all {
      let icon = try #require(ToolIcon.named(tool.id), "\(tool.id)")
      #expect(tool.name == icon.name)
      #expect(tool.systemImage == icon.systemImage)
      let link = try #require(URL(string: "beagle://\(tool.id)"))
      #expect(Tools.path(for: link)?.count == 1, "\(tool.id)")
    }
    #expect(Tools.named("rca")?.name == "RCA")
    #expect(Tools.named("sandbox")?.systemImage == "shippingbox")
  }

  @Test func findsAToolByName() {
    #expect(Tools.named("scout")?.name == "Scout")
    #expect(Tools.named("serve") == nil)
  }
}

/// Where a tapped notification's `beagle://` link goes (docs/serve-push.md).
@MainActor
struct LinkTests {
  @Test func aTaskLinkOpensTheProjectThenTheTask() throws {
    let routes = try #require(
      ScoutTool.links(["projects", "rate-limit-the-api", "tasks", "03-pr"]))
    #expect(routes.count == 2)
    #expect(
      routes[0] as? ProjectRoute
        == ProjectRoute(id: "rate-limit-the-api", title: "rate-limit-the-api"))
    #expect(
      routes[1] as? TaskRoute
        == TaskRoute(project: "rate-limit-the-api", task: "03-pr", title: "03-pr"))
  }

  @Test func aProjectLinkStopsAtTheProject() throws {
    let routes = try #require(ScoutTool.links(["projects", "tidy-the-docs"]))
    #expect(
      routes.map { $0 as? ProjectRoute } == [
        ProjectRoute(id: "tidy-the-docs", title: "tidy-the-docs")
      ])
    #expect(ScoutTool.links([])?.isEmpty == true)
  }

  @Test func unknownShapesOpenNothing() {
    #expect(ScoutTool.links(["projects", "a", "log"]) == nil)
    #expect(ScoutTool.links(["rca", "x"]) == nil)
  }

  @Test func theToolRegistryRoutesByHost() throws {
    let link = try #require(URL(string: "beagle://scout/projects/p/tasks/01-t"))
    #expect(Tools.path(for: link)?.count == 3)
    #expect(Tools.path(for: try #require(URL(string: "beagle://scout")))?.count == 1)
    #expect(Tools.path(for: try #require(URL(string: "beagle://pair?server=x&token=y"))) == nil)
    let run = try #require(URL(string: "beagle://sandbox/fix-retry-3f9a"))
    #expect(Tools.path(for: run)?.count == 2)
    #expect(Tools.path(for: try #require(URL(string: "https://scout/projects/p"))) == nil)
  }

  @Test func aPushLinkInAShapeNoScreenKnowsOpensHome() throws {
    for link in ["BEAGLE://Scout/projects/p/log", "beagle://scout/whatever"] {
      #expect(Tools.opensHome(try #require(URL(string: link))), "\(link)")
    }
    for link in [
      "beagle://pair?server=x&token=y", "beagle://scout/projects/p", "https://sandbox/x",
      "beagle://made-up-tool/x", "beagle://sandbox/fix-retry-3f9a", "beagle://sandbox/Odd/x",
      "beagle://recap/widgets-12", "beagle://standup/2026-12-01", "beagle://rca/2026-12-01-x",
    ] {
      #expect(!Tools.opensHome(try #require(URL(string: link))), "\(link)")
    }
  }
}

/// Where a tapped rex notification's link goes: `beagle://rex/sessions/<percent-encoded id>`.
@MainActor
struct RexLinkTests {
  let session = "session:01a251ad-b1ef-7c3c-80b1-efb0837c514b"

  @Test func aSessionLinkOpensThatSession() throws {
    #expect(
      RexTool.links(["sessions", session]).map { $0.map { $0 as? RexSessionRoute } } == [
        RexSessionRoute(id: session)
      ])
  }

  @Test func theRegistryDecodesThePercentEncodedId() throws {
    let link = try #require(
      URL(string: "beagle://rex/sessions/session%3A01a251ad-b1ef-7c3c-80b1-efb0837c514b"))
    let path = try #require(Tools.path(for: link))
    #expect(path.count == 2)
    var expected = NavigationPath()
    expected.append(HomeRoute.tool("rex"))
    expected.append(RexSessionRoute(id: session))
    #expect(path == expected)
  }

  @Test func anyOtherRexLinkOpensTheSessionListNotThePairSheet() throws {
    #expect(RexTool.links([])?.isEmpty == true)
    #expect(RexTool.links(["sessions"])?.isEmpty == true)
    #expect(RexTool.links(["sessions", ""])?.isEmpty == true)
    #expect(RexTool.links(["sessions", "a", "b"])?.isEmpty == true)
    #expect(RexTool.links(["tabs", "x"])?.isEmpty == true)
    for text in ["beagle://rex", "beagle://rex/", "beagle://rex/whatever/else"] {
      #expect(Tools.path(for: try #require(URL(string: text)))?.count == 1, "\(text)")
    }
  }
}

/// Where an agent link goes: `beagle://agent/runs/<id>[/log]`.
@MainActor
struct AgentLinkTests {
  let run = "implement-20261208190703-a1b2a1b2"

  @Test func aRunLinkOpensThatRun() {
    #expect(
      AgentTool.links(["runs", run]).map { $0.map { $0 as? RunRoute } } == [
        RunRoute(id: run, title: run)
      ])
  }

  @Test func aLogLinkOpensTheRunThenItsLog() throws {
    let routes = try #require(AgentTool.links(["runs", run, "log"]))
    #expect(routes.count == 2)
    #expect(routes[1] as? RunLogRoute == RunLogRoute(id: run))
  }

  @Test func otherAgentLinksOpenTheJobsOrEveryRun() throws {
    #expect(AgentTool.links([])?.isEmpty == true)
    #expect(AgentTool.links(["jobs", "x"])?.isEmpty == true)
    #expect(AgentTool.links(["runs"]).map { $0.map { $0 as? AllRunsRoute } } == [AllRunsRoute()])
    let link = try #require(URL(string: "beagle://agent/runs/\(run)/log"))
    #expect(Tools.path(for: link)?.count == 3)
  }
}

/// Where a tandem link goes: `beagle://tandem/<owner>/<repo>/<n>` (docs/serve-push.md, Tandem).
@MainActor
struct TandemLinkTests {
  @Test func aPRLinkOpensThatPR() {
    #expect(
      TandemTool.links(["acme", "widgets", "42"]).map { $0.map { $0 as? TandemPRRoute } } == [
        TandemPRRoute(repo: "acme/widgets", number: 42)
      ])
  }

  @Test func theRegistryOpensTheQueueThenThePR() throws {
    let link = try #require(URL(string: "beagle://tandem/acme/widgets/42"))
    let path = try #require(Tools.path(for: link))
    var expected = NavigationPath()
    expected.append(HomeRoute.tool("tandem"))
    expected.append(TandemPRRoute(repo: "acme/widgets", number: 42))
    #expect(path == expected)
  }

  @Test func anyOtherTandemLinkOpensTheQueueNotThePairSheet() throws {
    for segments in [
      [], ["acme"], ["acme", "widgets"], ["acme", "widgets", "x"], ["acme", "widgets", "0"],
      ["acme", "widgets", "-1"], ["", "widgets", "42"], ["acme", "", "42"],
      ["acme", "widgets", "42", "files"],
    ] {
      #expect(TandemTool.links(segments)?.isEmpty == true, "\(segments)")
    }
    for text in ["beagle://tandem", "beagle://tandem/", "beagle://tandem/acme/widgets/pull/42"] {
      #expect(Tools.path(for: try #require(URL(string: text)))?.count == 1, "\(text)")
    }
  }
}

/// Where a sandbox push's link goes: `beagle://sandbox/<id>` (docs/serve-push.md, Sandbox).
@MainActor
struct SandboxLinkTests {
  @Test func aRunLinkOpensThatRun() {
    #expect(
      SandboxTool.links(["fix-retry-3f9a"]).map { $0.map { $0 as? SandboxRunRoute } } == [
        SandboxRunRoute(id: "fix-retry-3f9a", title: "fix-retry-3f9a")
      ])
  }

  @Test func theRegistryOpensTheListThenTheRun() throws {
    let link = try #require(URL(string: "beagle://sandbox/fix-retry-3f9a"))
    let path = try #require(Tools.path(for: link))
    var expected = NavigationPath()
    expected.append(HomeRoute.tool("sandbox"))
    expected.append(SandboxRunRoute(id: "fix-retry-3f9a", title: "fix-retry-3f9a"))
    #expect(path == expected)
    #expect(!Tools.opensHome(link))
  }

  @Test func anyOtherSandboxLinkOpensTheListNotThePairSheet() throws {
    for segments in [[], [""], ["Fix"], ["-x"], ["a b"], ["fix-retry-3f9a", "log"]] {
      #expect(SandboxTool.links(segments)?.isEmpty == true, "\(segments)")
    }
    for text in ["beagle://sandbox", "beagle://sandbox/", "beagle://sandbox/a/b"] {
      #expect(Tools.path(for: try #require(URL(string: text)))?.count == 1, "\(text)")
    }
  }
}

/// Where a recap push's link goes: `beagle://recap/<id>` (docs/serve-push.md, Recap).
@MainActor
struct RecapLinkTests {
  @Test func aRecapLinkOpensThatRecap() {
    #expect(
      RecapTool.links(["widgets-12"]).map { $0.map { $0 as? RecapRoute } } == [
        RecapRoute(id: "widgets-12")
      ])
  }

  @Test func theRegistryOpensTheListThenTheRecap() throws {
    let link = try #require(URL(string: "beagle://recap/widgets-12"))
    let path = try #require(Tools.path(for: link))
    var expected = NavigationPath()
    expected.append(HomeRoute.tool("recap"))
    expected.append(RecapRoute(id: "widgets-12"))
    #expect(path == expected)
    #expect(!Tools.opensHome(link))
  }

  @Test func anyOtherRecapLinkOpensTheListNotThePairSheet() throws {
    for segments in [[], [""], ["widgets-12", "diff"]] {
      #expect(RecapTool.links(segments)?.isEmpty == true, "\(segments)")
    }
    for text in ["beagle://recap", "beagle://recap/", "beagle://recap/a/b"] {
      #expect(Tools.path(for: try #require(URL(string: text)))?.count == 1, "\(text)")
    }
  }
}

/// Where a standup push's link goes: `beagle://standup/<date>` (docs/serve-push.md, Standup).
@MainActor
struct StandupLinkTests {
  @Test func aStandupLinkOpensThatDaysReport() {
    #expect(
      StandupTool.links(["2026-11-20"]).map { $0.map { $0 as? StandupRoute } } == [
        StandupRoute(date: "2026-11-20")
      ])
  }

  @Test func theRegistryOpensTheLatestThenThatReport() throws {
    let link = try #require(URL(string: "beagle://standup/2026-11-20"))
    let path = try #require(Tools.path(for: link))
    var expected = NavigationPath()
    expected.append(HomeRoute.tool("standup"))
    expected.append(StandupRoute(date: "2026-11-20"))
    #expect(path == expected)
    #expect(!Tools.opensHome(link))
  }

  @Test func anyOtherStandupLinkOpensTheLatestNotThePairSheet() throws {
    for segments in [[], [""], ["2026-11-20", "ABC-123"]] {
      #expect(StandupTool.links(segments)?.isEmpty == true, "\(segments)")
    }
    for text in ["beagle://standup", "beagle://standup/", "beagle://standup/a/b"] {
      #expect(Tools.path(for: try #require(URL(string: text)))?.count == 1, "\(text)")
    }
  }
}

/// Where an RCA push's link goes: `beagle://rca/<id>` (docs/serve-push.md, RCA).
@MainActor
struct RcaLinkTests {
  @Test func anRcaLinkOpensThatRca() {
    #expect(
      RcaTool.links(["2026-12-01-x"]).map { $0.map { $0 as? RcaRoute } } == [
        RcaRoute(id: "2026-12-01-x")
      ])
  }

  @Test func theRegistryOpensTheListThenTheRca() throws {
    let link = try #require(URL(string: "beagle://rca/2026-12-01-x"))
    let path = try #require(Tools.path(for: link))
    var expected = NavigationPath()
    expected.append(HomeRoute.tool("rca"))
    expected.append(RcaRoute(id: "2026-12-01-x"))
    #expect(path == expected)
    #expect(!Tools.opensHome(link))
  }

  @Test func anyOtherRcaLinkOpensTheListNotThePairSheet() throws {
    for segments in [[], [""], ["2026-12-01-x", "summary"]] {
      #expect(RcaTool.links(segments)?.isEmpty == true, "\(segments)")
    }
    for text in ["beagle://rca", "beagle://rca/", "beagle://rca/a/b"] {
      #expect(Tools.path(for: try #require(URL(string: text)))?.count == 1, "\(text)")
    }
  }
}
