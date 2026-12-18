//! `beagle crew --help`.

/// `beagle crew --help`.
pub(crate) const HELP: &str = "\
beagle crew — one manager chat, a lead per scout project, and workers.

  beagle crew setup [--check] [--config PATH]
      start here: checks crew.toml (offers a starter), claude, beagle, the
      /crew skill, gitleaks, Rex, the watcher and Claude Code's trust of
      every crew folder, fixing each after asking (trust: Claude's own
      prompt in a window, for you to click); --check only reports, exit 1
      while anything is left
  beagle crew [status] [--json] [--config PATH]
      every open scout project: its lead (alive, dead, stopped, retired,
      none), current task, status, and last log line with its age; then
      every blocked task's question and the window to answer it in.
      --json for the manager. Reads files; no model calls. With no
      arguments on a terminal: the live TUI (crew/docs/tui.md)
  beagle crew manager [--fresh | --stop] [--config PATH]
      open the manager chat (window `manager` in the Rex session `crew`,
      named crew-manager, [roles.manager] model, effort and dir), focus it
      when it runs, resume it when it died; never a second one. --stop
      stops it (/exit, then SIGTERM) and shows it as stopped
  beagle crew config check [--config PATH]
      validate crew.toml (default ~/.config/beagle/crew.toml) and the repo
      rules; print it with defaults filled in, or every problem (exit 1)
  beagle crew rules [<project>] [--config PATH]
      which repo rule file (~/.config/beagle/crew/repos/*.md) each lead
      gets, from its folder's origin, and the mode (never, when-ready, push-main)
  beagle crew rules apply <file.md> --body <path> --approved <code>
                         [--docs <folder> | --no-docs] [--project <slug>]
      write a rule file's body (and its docs key) with the user's yes: the
      code of a block the user answered in the manager chat (relayed within
      7 days, for this project; a lead's own, else --project), once per
      file. match, merge, admin and the identity can't change; the old
      file is kept as <file.md>.bak-<unix>. `rules apply --help` says more
  beagle crew start <project> [--dir D] [--config PATH]
      start the project's lead: claude in a Rex window of the session
      `crew`, in the project's folder, named lead-<project>. A live lead is
      focused, a dead one resumed; never a second one
  beagle crew lead <project> [--fresh] [--config PATH]
      focus a live lead, or resume a dead or stopped one; --fresh stops it
      and starts a new session (a changed role prompt needs one)
  beagle crew stop <project> [--now] [--config PATH]
      ask the lead for its handoff ([leads] stop_timeout), then /exit,
      SIGTERM, and close its window; --now skips the handoff
  beagle crew stop --all [--yes] [--config PATH]
      the kill switch: sets STOP first (nothing starts or resumes, the
      watcher idles), asks every lead for its handoff (one wait, at most
      60s), stops every lead and the manager, and stops sandbox runs crew
      started. Asks first unless --yes. Works with a broken crew.toml
  beagle crew unstop [--config PATH]
      clear STOP (the user's alone); stopped leads stay stopped
  beagle crew audit [--since DUR] [--project P] [--json]
      the audit log (<state>/audit.jsonl): every start, resume, stop,
      retire, rename, nudge, refusal, kill-switch change, worker run and
      brain write, who asked (user, manager, lead:<project>, watcher,
      sweep) and the result. DUR: 30m, 2h, 1d
  beagle crew refresh <project> | --manager
      run by the watcher after an upgrade, when the session is idle: the
      lead's handoff, stop, and a new session on the new rules (the
      manager: /exit, then a new one). Without a handoff the lead runs on
  beagle crew ready <project>
      run by a lead: its handoff is written, stop may go on
  beagle crew hook prompt
      run by Claude Code in the manager chat (UserPromptSubmit), never by
      hand: notes what the user typed in <state>/relay/ledger.jsonl; a
      message starting with an open block's code (`k3f7 yes`) is relayed
      to that lead by the watcher, once the transcript shows it was typed
  beagle crew relay check <code>
      what happened to the answers sent with a code: pending, sent (with
      the words) or refused (with why)
  beagle crew sweep [--dry-run] [--json] [--config PATH]
      every lead against scout: retire leads of done/dropped projects
      (lessons + handoff, up to [leads] retire_timeout, then stop), resume
      crashed ones (at most [leads] max_restarts_per_day), and report
      records with no scout project and lead-*/crew-* sessions or crew
      windows crew has no record of (never touched); then retries the
      brain outbox (not with --dry-run)
  beagle crew watch [--config PATH]
      the background watcher: follows scout's events (window labels follow
      the task, closed projects retire), resumes crashed leads, tells
      leads when their sandboxed workers stop (and applies the
      [workers.sandbox] rules), sweeps every 5 minutes; SIGTERM stops it.
      STOP makes it idle
  beagle crew watch install [--config PATH] | uninstall | status
      the watcher as the launchd agent com.beagle.crew.watch (macOS; logs
      in <state>/logs)
  beagle crew brain write --brain <name> <changes.json | ->
      run by a lead: notes into a brain its project may write, through
      crew's own clone (gitleaks scan, push, retry); one that can't land
      waits in the outbox for the watcher. Format: `brain write --help`
  beagle crew brain ls --brain <name> [--query Q] | show --brain <name> <note>
      run by a lead: a brain its project may write, from crew's fetched
      copy: notes and hubs (or the ones matching Q), or one note's text
  beagle crew gh api [--repo OWNER/REPO] <gh api arguments…>
      run by a lead or the manager instead of `gh api` (denied to crew
      sessions): crew checks the call against a short list (GraphQL
      queries; resolving, unresolving or replying to a review thread; GET
      repos/<repo>/…; replying to or reacting to a PR review comment), in
      the session's own repo (a lead's origin, else --repo: a lead's
      repo), and runs it as that repo's gh_user. `gh api --help` lists it
  beagle crew gh <pr view|pr checks|pr diff|pr list|pr status|run view|
                  run list|issue view|issue list|repo view> [--repo R] [args…]
      run by a lead or the manager: a gh read of any repo R (a lead's own
      without --repo), run as R's gh_user. `gh --help` lists what is refused
  beagle crew project add <slug> [--repo OWNER/NAME] [--dir PATH] [--brains a,b]
  beagle crew project set <slug> <repo|dir|brains> <value> | unset <slug> <key>
  beagle crew project show [<slug>]
      run by you or the manager (never a lead): add or change a project's
      [projects.<slug>] in crew.toml, checked as `config check` does before
      anything is written; comments and layout kept, every change audited.
      merge_on_green, roles, tool rules and limits stay yours to edit
  beagle crew worker run <plan.md> [--task NN] | resume <id> [--plan P]
      run by a lead: a sandboxed worker on its task (`beagle sandbox run
      --detach`, model from [roles.sandbox_worker]), or resume its own
      stopped one within the [workers.sandbox] caps (past one: task blocked)
  beagle crew skill install | status
      copy the /crew skill to ~/.claude/skills/crew (a symlink there is
      replaced by the copy), or say whether it matches this binary's
  beagle crew version

crew.toml sets each role's runner, model and effort ([roles.manager],
[roles.lead], [roles.worker], [roles.sandbox_worker]), the brains
([[brains]]), project folders ([projects.<slug>]), and the limits. Crew
writes only a project's repo, dir and brains, through `project`. State: ~/.local/state/beagle/crew ($BEAGLE_CREW_STATE);
a STOP file there (`stop --all`) refuses every start and resume until
`beagle crew unstop`. Limits crew enforces itself: [limits] max_leads on
every start and resume, [leads] max_restarts_per_day on automatic ones,
[limits] max_workers_per_lead and [workers.sandbox] caps on sandboxed
workers, and a lead may not start, resume or stop leads. The design:
crew/docs/design.md.
";
