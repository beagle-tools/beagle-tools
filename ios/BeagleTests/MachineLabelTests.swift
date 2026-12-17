import Testing

@testable import Beagle

/// Which Mac a push came from (`beagle.machine`) and how the banner names it (docs/multi-mac.md).
struct MachineLabelTests {
  @Test func readsTheMachineAPushNames() {
    let named = ToolNotification.machine(
      in: ["beagle": ["tool": "scout", "machine": ["id": "m-1", "label": " Studio "]]])
    #expect(named?.id == "m-1")
    #expect(named?.label == "Studio")
    #expect(ToolNotification.machine(in: ["beagle": ["machine": ["id": "m-1"]]])?.label == "")
  }

  @Test func anOlderMacsPushNamesNoMachine() {
    #expect(ToolNotification.machine(in: ["beagle": ["tool": "scout"]]) == nil)
    #expect(ToolNotification.machine(in: ["beagle": ["machine": ["label": "Studio"]]]) == nil)
    #expect(ToolNotification.machine(in: ["beagle": ["machine": ["id": ""]]]) == nil)
    #expect(ToolNotification.machine(in: [:]) == nil)
  }

  @Test func theMacsLabelLeadsTheBoldLine() {
    #expect(
      ToolNotification.labelled("rate-limit-the-api", by: "Studio")
        == "Studio · rate-limit-the-api")
    #expect(ToolNotification.labelled(nil, by: "Studio") == "Studio")
    #expect(ToolNotification.labelled("rate-limit-the-api", by: "") == "rate-limit-the-api")
    #expect(ToolNotification.labelled("rate-limit-the-api", by: nil) == "rate-limit-the-api")
    #expect(ToolNotification.labelled(nil, by: nil) == nil)
  }
}
