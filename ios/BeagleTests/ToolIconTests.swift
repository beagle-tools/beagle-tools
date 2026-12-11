import Foundation
import Testing
import UIKit
import UserNotifications

@testable import Beagle

/// The tool a push names (`beagle.tool`) and the icon the notification service draws for it.
struct ToolIconTests {
  @Test func eachPushingToolHasItsNameAndSymbol() throws {
    let expected = [
      ("scout", "Scout", "binoculars"), ("agent", "Agent", "cpu"), ("rex", "Rex", "terminal"),
      ("rca", "RCA", "stethoscope"), ("tandem", "Tandem", "arrow.triangle.pull"),
      ("recap", "Recap", "doc.text.magnifyingglass"), ("standup", "Standup", "person.3"),
      ("server-mode", "Server mode", "server.rack"), ("sandbox", "Sandbox", "shippingbox"),
      ("beagle", "Beagle", "pawprint.fill"),
    ]
    for (id, name, symbol) in expected {
      let icon = try #require(ToolIcon.named(id), "\(id)")
      #expect(icon.name == name)
      #expect(icon.systemImage == symbol)
      #expect(icon.tint.count == 3)
    }
  }

  @Test func anUnknownToolHasNoIcon() {
    #expect(ToolIcon.named("made-up-tool") == nil)
    #expect(ToolIcon.named("") == nil)
    #expect(ToolIcon.named("Scout") == nil)
  }

  @Test func eachToolHasItsOwnTint() {
    #expect(Set(ToolIcon.all.map(\.tint)).count == ToolIcon.all.count)
  }

  @Test @MainActor func theHomeScreenUsesTheSameSymbols() throws {
    for id in ["scout", "rex", "agent", "recap", "standup", "rca", "tandem", "sandbox"] {
      let tool = try #require(Tools.named(id))
      #expect(tool.systemImage == ToolIcon.named(id)?.systemImage)
      #expect(tool.name == ToolIcon.named(id)?.name)
    }
  }

  @Test func everySymbolDrawsToAPNG() throws {
    for icon in ToolIcon.all {
      let png = try #require(icon.png(side: 64), "\(icon.id)")
      let image = try #require(UIImage(data: png))
      #expect(image.size == CGSize(width: 64, height: 64))
    }
  }

  @Test func readsTheToolFromThePush() {
    #expect(ToolNotification.tool(in: ["beagle": ["tool": "scout", "kind": "blocked"]]) == .scout)
    #expect(ToolNotification.tool(in: ["beagle": ["tool": "beagle"]]) == .beagle)
    #expect(ToolNotification.tool(in: ["beagle": ["tool": "tandem"]]) == .tandem)
    #expect(ToolNotification.tool(in: ["beagle": ["tool": "sandbox"]]) == .sandbox)
    #expect(ToolNotification.tool(in: ["beagle": ["tool": "made-up-tool"]]) == nil)
    #expect(ToolNotification.tool(in: ["beagle": ["kind": "blocked"]]) == nil)
    #expect(ToolNotification.tool(in: ["beagle": ["tool": 1]]) == nil)
    #expect(ToolNotification.tool(in: [:]) == nil)
  }

  @Test func theIntentIsFromTheTool() throws {
    let intent = try #require(ToolNotification.intent(from: .rex, conversation: "rex-s1"))
    #expect(intent.sender?.displayName == "Rex")
    #expect(intent.sender?.image != nil)
    #expect(intent.conversationIdentifier == "rex-s1")
    #expect(intent.speakableGroupName == nil)
  }

  @Test func anUnknownOrMissingToolLeavesThePushAsItCame() {
    for userInfo: [AnyHashable: Any] in [
      ["beagle": ["tool": "made-up-tool"]], ["beagle": ["link": "beagle://scout"]], [:],
    ] {
      let content = UNMutableNotificationContent()
      content.title = "Blocked"
      content.body = "03-pr needs you"
      content.userInfo = userInfo
      #expect(ToolNotification.updating(content) === content)
    }
  }
}

/// The banner's bold line is the push's title minus a leading tool-name prefix.
struct GroupNameTests {
  @Test func dropsTheToolPrefix() {
    #expect(
      ToolNotification.groupName(title: "Scout · rate-limit-the-api", tool: .scout)
        == "rate-limit-the-api")
    #expect(ToolNotification.groupName(title: "Rex · Dotfiles", tool: .rex) == "Dotfiles")
  }

  @Test func keepsATitleWithoutThePrefix() {
    #expect(
      ToolNotification.groupName(title: "rate-limit-the-api", tool: .scout)
        == "rate-limit-the-api")
    #expect(ToolNotification.groupName(title: "Rex · Dotfiles", tool: .scout) == "Rex · Dotfiles")
  }

  @Test func anEmptyTitleHasNoGroup() {
    #expect(ToolNotification.groupName(title: "", tool: .scout) == nil)
    #expect(ToolNotification.groupName(title: "Scout · ", tool: .scout) == nil)
  }

  @Test func theSubtitleLeadsTheBody() {
    #expect(
      ToolNotification.text(subtitle: "Blocked", body: "03-pr needs you")
        == "Blocked\n03-pr needs you")
    #expect(ToolNotification.text(subtitle: "", body: "03-pr needs you") == "03-pr needs you")
    #expect(ToolNotification.text(subtitle: "Blocked", body: "") == "Blocked")
  }

  @Test func theIntentIsAGroupNamedForTheProject() throws {
    let intent = try #require(
      ToolNotification.intent(from: .scout, conversation: "s", group: "rate-limit-the-api"))
    #expect(intent.speakableGroupName?.spokenPhrase == "rate-limit-the-api")
    #expect(intent.sender?.displayName == "Scout")
    #expect(intent.sender?.image != nil)
  }
}
