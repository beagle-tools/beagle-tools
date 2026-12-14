import BeagleAPI
import Foundation
import Testing

@testable import Beagle

/// Home and links follow the Mac's feature switches; Settings → Features words its rows.
@MainActor
struct FeatureSwitchTests {
  let list = FeatureList(features: [
    .init(id: "rca", name: "RCA", on: false),
    .init(id: "scout", name: "Scout", on: true),
    .init(id: "serve", name: "Server", on: true, core: true),
  ])

  @Test func homeHidesToolsThatAreOff() {
    let ids = Tools.visible(isOn: list.isOn).map(\.id)
    #expect(!ids.contains("rca"))
    #expect(ids.contains("scout"))
    // Tools the Mac doesn't list (an older Mac: everything on) stay.
    #expect(ids.contains("standup"))
    #expect(Tools.visible(isOn: FeatureList.allOn.isOn).count == Tools.all.count)
  }

  @Test func aLinkToAnOffToolIsCaught() throws {
    let rca = try #require(URL(string: "beagle://rca/2026-11-03-db-outage"))
    #expect(Tools.offTool(rca, isOn: list.isOn) == "rca")
    let scout = try #require(URL(string: "beagle://scout/projects/a"))
    #expect(Tools.offTool(scout, isOn: list.isOn) == nil)
    let pair = try #require(URL(string: "beagle://pair?url=x"))
    #expect(Tools.offTool(pair, isOn: { _ in false }) == nil)
  }

  @Test func crewIsMacOnly() {
    let crew = FeatureList.Feature(id: "crew", name: "Crew", on: true, summary: "Agent leads")
    #expect(FeaturesView.caption(crew, hasScreens: false) == "Mac only · Agent leads")
    #expect(FeaturesView.caption(crew, hasScreens: true) == "Agent leads")
    let bare = FeatureList.Feature(id: "x", name: "X", on: true)
    #expect(FeaturesView.caption(bare, hasScreens: true) == nil)
  }

  @Test func theOutcomeShowsNotesAndFailedSteps() throws {
    let json = """
      {"features":[],"problems":[],"dry_run":false,"actions":[
      {"what":"note","ok":true,"message":"also turning on scout (crew needs it)"},
      {"what":"beagle crew watch install","ok":false,"message":"launchctl failed"},
      {"what":"crew on","ok":true,"message":"crew is on"}]}
      """
    let change = try BeagleAPI.decoder.decode(FeatureChange.self, from: Data(json.utf8))
    #expect(
      FeaturesView.outcome(of: change)
        == "also turning on scout (crew needs it)\nFailed: beagle crew watch install — launchctl failed"
    )
    let quiet = """
      {"features":[],"problems":[],"dry_run":false,"actions":[{"what":"rca on","ok":true,"message":"rca is on"}]}
      """
    let plain = try BeagleAPI.decoder.decode(FeatureChange.self, from: Data(quiet.utf8))
    #expect(FeaturesView.outcome(of: plain) == nil)
  }
}
