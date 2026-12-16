#if DEBUG
  import Foundation

  /// The demo server's feature switches (docs/serve-api.md, Features): `GET /v1/features` (all
  /// on at launch), `PUT /v1/features/{id}` (with dry runs, refusals and notes as the Mac sends
  /// them), and `404 feature_off` for every route of a tool that is off.
  ///
  /// `-demo-features-off <ids>` starts with those tools off. Turning `agent` off is refused as busy (a job is running) until forced; `scout` can't go
  /// off while `crew` needs it; turning `crew` on turns `scout` on too.
  nonisolated enum DemoFeatures {
    private static let lock = NSLock()
    /// Off at launch: `-demo-features-off rex,rca`.
    nonisolated(unsafe) private static var off: Set<String> = {
      let args = CommandLine.arguments
      guard let at = args.firstIndex(of: "-demo-features-off"), at + 1 < args.count else {
        return []
      }
      return Set(args[at + 1].split(separator: ",").map(String.init))
    }()

    /// id, name, hard needs, summary; in the Mac's order, core tools last.
    static let tools: [(id: String, name: String, needs: [String], summary: String)] = [
      ("agent", "Agent", [], "Scheduled agent jobs"),
      ("crew", "Crew", ["scout"], "Agent leads that work scout projects"),
      ("rca", "RCA", [], "Root-cause write-ups"),
      ("recap", "Recap", [], "Plain-language PR recaps"),
      ("rex", "Rex", [], "Rex terminal sessions"),
      ("sandbox", "Sandbox", [], "Sandboxed agent runs"),
      ("scout", "Scout", [], "Multi-step agent projects"),
      ("standup", "Standup", [], "Daily standup reports"),
      ("tandem", "Tandem", [], "Pull request reviews"),
    ]
    static let core = [
      ("serve", "Server", "The API server for the phone"),
      ("server-mode", "Server mode", "Keeps this Mac awake as a server"),
    ]

    /// What the second demo Mac (the laptop) has off, always: it can't switch anything.
    static let laptopOff: Set<String> = ["rca", "rex"]

    /// Answers `method path`, or nil when it is neither a features route nor an off tool's.
    ///
    /// `fixedOff` answers for the second demo Mac: those tools off, and no switching.
    static func answer(
      _ method: String, _ path: String, _ body: Data, fixedOff: Set<String>? = nil
    ) -> (Int, Any)? {
      let parts = path.split(separator: "/").map(String.init)
      guard parts.count >= 2, parts[0] == "v1" else { return nil }
      if parts[1] != "features" {
        let id = parts[1]
        let isOff = fixedOff?.contains(id) ?? lock.withLock { off.contains(id) }
        guard isOff, let name = tools.first(where: { $0.id == id }) else { return nil }
        let message =
          "\(name.name) is turned off on this Mac — turn it on in Settings → Features, "
          + "or `beagle features on \(id)`"
        return (404, DemoData.error("feature_off", message))
      }
      switch (method, parts.count) {
      case ("GET", 2): return (200, document(fixedOff))
      case ("PUT", 3) where fixedOff != nil:
        return (409, DemoData.error("feature_busy", "the demo laptop can't switch tools"))
      case ("PUT", 3): return put(parts[2], body)
      default: return (405, DemoData.error("method_not_allowed", "\(method) isn't allowed here"))
      }
    }

    private static func put(_ id: String, _ body: Data) -> (Int, Any) {
      guard let request = try? JSONSerialization.jsonObject(with: body) as? [String: Any],
        let on = request["on"] as? Bool,
        Set(request.keys).isSubset(of: ["on", "dry_run", "force"])
      else {
        let message = "the body must be {\"on\": bool, \"dry_run\"?: bool, \"force\"?: bool}"
        return (400, DemoData.error("bad_request", message))
      }
      let dryRun = request["dry_run"] as? Bool ?? false
      let force = request["force"] as? Bool ?? false
      if core.contains(where: { $0.0 == id }) {
        return (409, DemoData.error("feature_core", "\(id) is always on"))
      }
      guard tools.contains(where: { $0.id == id }) else {
        return (404, DemoData.error("not_found", "no tool \(id)"))
      }
      return lock.withLock { () -> (Int, Any) in
        var actions: [[String: Any]] = []
        var next = off
        if on {
          for need in tools.first(where: { $0.id == id })?.needs ?? [] where off.contains(need) {
            actions.append(step("note", "also turning on \(need) (\(id) needs it)"))
            next.remove(need)
            actions.append(step("\(need) on", "\(need) is on"))
          }
          next.remove(id)
          actions.append(step("\(id) on", "\(id) is on"))
        } else {
          if let user = tools.first(where: { $0.needs.contains(id) && !off.contains($0.id) }) {
            let message =
              "\(user.id) needs \(id) — turn \(user.id) off first: "
              + "beagle features off \(user.id) \(id)"
            return (409, DemoData.error("feature_needed", message))
          }
          if id == "agent" && !force {
            let message =
              "agentd is running a job (nightly-digest); turn it off anyway to let "
              + "it finish, or wait"
            return (409, DemoData.error("feature_busy", message))
          }
          let done = dryRun ? "would run (dry run)" : "done"
          actions.append(step("beagle \(id) agent uninstall (com.beagle.agentd)", done))
          actions.append(step("park ~/.claude/skills/\(id) → ~/.local/state/beagle/…", done))
          next.insert(id)
          actions.append(step("\(id) off", "\(id) is off"))
        }
        if !dryRun { off = next }
        var answer = document(next)
        answer["dry_run"] = dryRun
        answer["actions"] = actions
        return (200, answer)
      }
    }

    private static func step(_ what: String, _ message: String) -> [String: Any] {
      ["what": what, "ok": true, "message": message]
    }

    /// The list with `offNow` off (the current state when nil).
    static func document(_ offNow: Set<String>? = nil) -> [String: Any] {
      let offNow = offNow ?? lock.withLock { off }
      let rows = tools.map { tool -> [String: Any] in
        [
          "id": tool.id, "name": tool.name, "on": !offNow.contains(tool.id), "core": false,
          "needs": tool.needs, "uses": [], "summary": tool.summary,
          "needed_by": tools.filter { $0.needs.contains(tool.id) }.map(\.id),
        ]
      }
      let coreRows = core.map { id, name, summary -> [String: Any] in
        [
          "id": id, "name": name, "on": true, "core": true, "needs": [], "uses": [],
          "needed_by": [], "summary": summary,
        ]
      }
      return ["features": rows + coreRows, "problems": []]
    }
  }
#endif
