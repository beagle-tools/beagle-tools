#if DEBUG
  import Foundation

  /// The demo server's standup routes (docs/serve-api.md, Standup): `GET /v1/standup` with three
  /// reports, and `GET /v1/standup/{date|latest}`.
  ///
  /// 2026-11-20 (the latest) is the full one: an overview with a wide diagram and a ticket in every
  /// state bucket, most active first, one with a diagram and two PRs, one with no write-up yet.
  /// 2026-11-19 has no headline and no tickets.
  nonisolated enum DemoStandup {
    static let latest = "2026-11-20"

    static func answer(_ method: String, _ path: String) -> (Int, Any)? {
      guard method == "GET", path == "/v1/standup" || path.hasPrefix("/v1/standup/") else {
        return nil
      }
      if path == "/v1/standup" { return (200, ["reports": rows]) }
      let date = String(path.dropFirst("/v1/standup/".count))
      guard let report = reports[date == "latest" ? latest : date] else {
        return (404, DemoData.error("not_found", "no report for `\(date)`"))
      }
      return (200, report)
    }

    static var rows: [[String: Any]] {
      [
        row(latest, "Webhook retries land", "2026-11-19", tickets.count),
        row("2026-11-19", nil, "2026-11-18", 0),
        row("2026-11-18", "Dashboard groundwork", "2026-11-17", 1),
      ]
    }

    static func row(_ date: String, _ title: String?, _ since: String, _ count: Int) -> [String:
      Any]
    {
      ["date": date, "title": title ?? NSNull(), "since": since, "tickets": count]
    }

    static var reports: [String: Any] {
      [
        latest: report(
          latest, "Friday", "Webhook retries land", since: "2026-11-19", overview: overview,
          diagrams: [diagram("01-flow", flow)], tickets: tickets),
        "2026-11-19": report(
          "2026-11-19", "Thursday", nil, since: "2026-11-18",
          overview: "# Since last standup\n\nA quiet day: reviews only.\n", diagrams: [],
          tickets: []),
        "2026-11-18": report(
          "2026-11-18", "Wednesday", "Dashboard groundwork", since: "2026-11-17",
          overview: "# Since last standup\n\nStarted the retry dashboard.\n", diagrams: [],
          tickets: [
            ticket(
              "ABC-118", "Sketch the retry dashboard", "In Progress", "progress", ["dashboard"],
              prs: [], summary: "## TL;DR\n\nA first sketch of the retry dashboard.\n")
          ]),
      ]
    }

    static func report(
      _ date: String, _ weekday: String, _ title: String?, since: String, overview: String,
      diagrams: [[String: Any]], tickets: [[String: Any]]
    ) -> [String: Any] {
      [
        "date": date, "weekday": weekday, "title": title ?? NSNull(), "since": since,
        "created": "\(date)T11:00:00-05:00", "overview": overview, "diagrams": diagrams,
        "tickets": tickets, "warnings": [],
      ]
    }

    static func diagram(_ name: String, _ text: String) -> [String: Any] {
      ["name": name, "text": text, "ansi": text]
    }

    static func ticket(
      _ id: String, _ title: String, _ state: String?, _ kind: String, _ systems: [String],
      prs: [Int], summary: String, diagrams: [[String: Any]] = []
    ) -> [String: Any] {
      [
        "id": id, "title": title, "url": "https://tracker.example.com/\(id)",
        "state": state ?? NSNull(), "state_kind": kind, "systems": systems,
        "prs": prs.map { "https://github.com/acme/widgets/pull/\($0)" }, "summary": summary,
        "diagrams": diagrams,
      ]
    }

    static var tickets: [[String: Any]] {
      [
        ticket(
          "ABC-124", "Batch the delivery log writes", "In Progress", "progress", ["webhooks"],
          prs: [44], summary: "## TL;DR\n\nThe delivery log writes in batches of 100.\n"),
        ticket(
          "ABC-123", "Retry webhook deliveries", "In Review", "review", ["webhooks", "queue"],
          prs: [42, 43], summary: retrySummary, diagrams: [diagram("01-retry", retry)]),
        ticket(
          "ABC-130", "Retry dashboard", "Blocked", "blocked", ["dashboard"], prs: [],
          summary: "## TL;DR\n\nWaiting on a design call for the dashboard layout.\n"),
        ticket(
          "ABC-120", "Fix broken links in the guide", "Done", "done", ["docs"], prs: [7],
          summary: "## TL;DR\n\nThe guide links work again.\n"),
        ticket(
          "ABC-131", "Plan the alerting thresholds", "Todo", "todo", [], prs: [],
          summary: "## TL;DR\n\nNot started.\n"),
        ticket("ABC-140", "Triage the flaky test", "Parked", "other", ["ci"], prs: [], summary: ""),
      ]
    }

    static let overview = """
      # Since last standup

      Webhook retries are **in review**, the dashboard is blocked on a design call, and the docs \
      fix merged.

      - `acme/widgets#42` retries failed deliveries with backoff
      - The retry dashboard waits on ABC-130
      """

    static let flow = """
       deliver ──▶ endpoint ──▶ 2xx? ──no──▶ wait 1s, 2s, 4s, 8s ──▶ deliver again ──▶ give up after 5
      """

    static let retrySummary = """
      ## TL;DR

      Failed webhook deliveries are **retried with exponential backoff** instead of being dropped.

      ## Where it stands

      In review on `acme/widgets#42`; `#43` adds the metrics.

      ## What we need to do

      - Answer the review comments
      - Merge, then watch the retry rate for a day
      """

    static let retry = """
       queue ──▶ worker ──▶ endpoint
         ▲                    │
         └──── retry (backoff) ◀┘ on 5xx or timeout, up to five attempts before the dead-letter queue
      """
  }
#endif
