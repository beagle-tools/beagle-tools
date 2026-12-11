# Research: brain reads and writes under crew

Task 03 of the `beagle-crew` scout project. Input for `crew/docs/design.md`
(task 04).

Paths here are placeholders. `<brain-repo>` is the git repo that holds the
brains, `<brain-root>` its vault folder, and `<brain-root>/<brain-name>/` one
brain. The real paths and the rule for which brain gets what live only in the
user's `crew.toml` and private instructions.

## Summary

- **Today, one session writes at a time.** The read and write skills have no
  lock, never pull before writing, and don't say whether to push. That is fine
  for one chat. It breaks with several leads.
- **The experiment found four ways it breaks:**
  1. Two writers in one working copy fail on git's `index.lock`.
  2. Two edits to one note conflict even when they touch different sections,
     because both writers change the `updated:` line.
  3. Two new notes that each add a line to the same hub conflict.
  4. Unrelated uncommitted work in the same repo blocks `git pull --rebase`.
- **The usual fixes have problems.** A `union` merge driver on hub files
  silently writes a second `updated:` key, which breaks the frontmatter.
  `--autostash` works, but it stashes and re-applies other sessions'
  uncommitted work.
- **This protocol survived the test.** Crew writes only through `beagle crew
  brain write`, in a crew-owned clone, under a lock. On each attempt it fetches,
  resets to `origin/main`, re-applies the change from scratch, commits only the
  paths it touched and pushes, retrying on a rejected push. Git never merges
  note text. With 4 writers on 2 clones and 60 notes, there were 0 conflicts, 0
  duplicate hub links and the frontmatter stayed valid. Re-running the same
  writes changed nothing. Under deliberate nonstop load, 1 write in 60 gave up
  after 8 short retries. So the protocol needs exponential backoff and an
  outbox: a write that gives up waits in the outbox and is retried later.
- **Only leads write, at task or project close.** Workers never write.
  Sandboxed workers never see a brain. The lead puts the excerpts a worker
  needs into the plan's `## Context`, and turns the worker's checkpoint and
  stop summary into notes itself.
- **Every write is scanned before commit.** A `gitleaks` scan of the staged
  files, plus crew's own rules, blocks the write. A hit is never quietly
  redacted. `gitleaks` caught test AWS and GitHub tokens but not a plain
  `password: …` line, so crew needs extra rules of its own.

## How the brain skills work today

### Layout and format

- Several brains sit side by side under `<brain-root>/`. Each one is a
  standalone Obsidian vault with its own `.obsidian/` settings (tracked in
  git). Obsidian's per-user files (`workspace.json`, cache, `.trash/`) are
  ignored by git. A shared `CONTRIBUTING.md` at `<brain-root>/` holds the
  writing standards.
- A note is one Markdown file named for its topic. The filename is the label
  of its dot in the graph view, so generic names (`README`, `index`, `notes`,
  …) are banned. Frontmatter is `title`, `tags` (usually two), `created` and
  `updated`. There is a template in each brain's `_templates/note.md`
  (summary line, Context, Details, Related).
- **One concept per note.** The main rule is "write durable, link volatile":
  write the concept and the reason behind it, and link to where exact values,
  commands and versions live instead of copying them.
- **Structure comes from links, not folders.** Each brain has a `Home` note
  that links to named hub notes (maps of content, or MOCs), one per area. Each
  hub links to that area's notes. A new note must be linked from a hub in the
  same commit. Links never cross brains.
- **Self-healing.** A reader that finds a stale note fixes it and bumps
  `updated:`, or marks it `> ⚠️ NEEDS VERIFICATION`. This means the read skill
  also writes.

### Read skill

1. Pick the brain from the private routing rule. If unsure, search all of
   them.
2. Search with `rg -i -l "<terms>"`, then read the best matches in full.
3. Follow `[[wikilinks]]` and hubs one hop out.
4. Answer, citing note names. Follow links to the source of truth for
   anything volatile.
5. Fix stale notes on sight and commit the fix.

There is no index or embedding store. Search is plain text search plus walking
the links.

### Write skill

1. Read the standards and pick the brain. If it's ambiguous, ask the user.
2. Search for an existing note. If there is one, edit it in place; otherwise
   create a new note.
3. Write the note from the template.
4. Link it from a hub.
5. Fix anything stale on the way.
6. Commit straight to `main`, one logical change per commit, with a message
   like `<brain-name>: add <topic> note`. Push "if the workflow pushes",
   otherwise leave it committed.

### Gaps that matter for crew

- No lock, no fetch or pull before writing, no retry, and no clear push rule.
- `<brain-repo>` holds more than the brains: other config, skills, scripts. Other
  sessions often leave uncommitted changes in it. A careless `git add -A` or
  `git commit -a` would sweep their work into a brain commit.
- Every write (new note, edit, self-heal) changes the `updated:` line. Every
  new note also changes a hub. These two shared spots are where conflicts
  happen.
- The skills already say "no secrets", but nothing checks.

## The concurrent-write experiment

The test used a throwaway setup in a scratch folder: a bare `origin` repo, two
clones (`a` and `b`, standing in for two machines or checkouts) and invented
notes with the real structure (`Home` → one hub → a few topic notes, the same
frontmatter). No real vault was touched.

| # | Scenario | Result |
|---|---|---|
| S1a | A and B change the same line of one note. A pushes. | B's push is rejected (`fetch first`). `git pull --rebase` gives `CONFLICT (content)`. This is a real conflict that needs a decision. |
| S1b | A and B edit **different sections** of one note, and bump `updated:` to different dates. | **Conflict anyway.** The only overlapping hunk is the `updated:` line. |
| S1c | Same as S1b, but both bump `updated:` to the same date. | Rebase succeeds. Identical changes on both sides merge cleanly. |
| S2a | A and B each add a new note and append its link to the same hub. | `CONFLICT` in the hub. Both appended at the same spot. |
| S2b | S2a with `merge=union` on hub files in `.gitattributes`. | Rebase succeeds and both links are kept. |
| S2c | S2b, and both also bump the hub's `updated:` to different dates. | Rebase "succeeds", but the hub now has **two `updated:` keys**. The YAML is broken, silently. |
| S3a | B has 2 unpushed commits that don't overlap with A's. A pushes. | B's push is rejected. `git pull --rebase` replays both commits cleanly and the push succeeds. |
| S3b | The working copy has another session's unrelated unstaged file. | `git pull --rebase` refuses: `cannot pull with rebase: You have unstaged changes`. `--autostash` works and puts the file back. `git add -A` would have committed it. |
| S4a | Two writers in **one working copy** commit 30 notes each in parallel, with no lock. | 8 of 60 commits failed: `Unable to create '.git/index.lock': File exists`. Those notes were left uncommitted. Any writer that runs plain `git add` then `git commit` (without naming paths) can also commit the other writer's staged file. |
| S4b | S4a with each write wrapped in `lockf` on one lock file. | 60 of 60 committed, nothing left over. |
| P1 | **The proposed protocol** (below): 2 clones × 2 writers, one lock per clone, 12–15 notes each, every note also adds a hub link. | All notes landed, with 0 conflicts, 0 conflict markers, 0 duplicate hub links and exactly one `updated:` key. Most writes succeeded on the first attempt. |
| P2 | Running P1's writes a second time. | Every write saw "already upstream" and was a no-op. The protocol is idempotent. |
| P3 | P1 under nonstop load, with no pause between writes. | About 1 in 60 writes **gave up** after 8 tries with 0.1–0.5 s pauses: the other clone pushed between this writer's fetch and push every time. In one case the write had in fact landed (a later run found it upstream). The give-up was a false failure, which shows the result check must compare against upstream. |
| K1 | A note with test AWS and GitHub tokens staged, then `gitleaks git --staged`. | Exit 1, with `aws-access-token` and `github-pat` found. A `password: <value>` line was **not** found. |

### What fixes what

- **Two writers in one working copy (S4):** a local lock. `lockf` (macOS) or
  `flock` (Linux) on a lock file fully fixed it. A pull/rebase retry does not
  help, because the failure is the index lock, not history.
- **Unpushed commits behind a newer remote (S3a):** `git pull --rebase` and
  retry is enough when edits don't overlap.
- **Shared `updated:` line and hub appends (S1b, S2a):** a rebase retry alone
  keeps conflicting. A union driver fixes appends but corrupts frontmatter.
  What works is **not merging text at all**: reset to the newest
  `origin/main` and re-apply the change to it. "Add this link to hub H if it
  isn't there" and "set `updated:` to the later of the two dates" are easy to
  re-apply.
- **A real same-line conflict (S1a):** no mechanism can decide this. Re-apply
  means the second writer re-reads the newer note and rewrites its change on
  top of it. If the change no longer fits, it goes back to a person or the
  lead (see "On conflict" below).
- **Dirty shared working copy (S3b):** don't write there. A crew-owned clone
  avoids it entirely. If crew must use a shared checkout, commit only named
  paths (`git commit -- <paths>`) and use `--autostash`.
- **Starvation (P3):** exponential backoff with jitter, a higher attempt cap,
  "already upstream" counted as success, and an outbox, so a write that gives
  up is retried later instead of lost.

## Proposed write protocol for crew

### Who writes

- **Leads only, and only at task close or project close.** The retire-on-close
  step (task 08) writes the project's lessons before the lead goes away.
- **Workers never write**, whether they are light subagents or sandboxed. They
  report learnings to their lead.
- **The manager doesn't write** unless the user asks it to directly in chat.
  Then it uses the same command.
- **Self-heal edits** that a lead's reading turns up go through the same
  protocol. The lead records them and writes them at close, together with its
  lessons.
- Agents never write through bare `git` in the brain repo. They write through
  `beagle crew brain write`, which crew runs.

### Granularity

- One note per lesson or concept, following the standards. Before writing, the
  lead searches the brain and **edits** an existing note if one fits, so it
  doesn't create a near-duplicate.
- Each note gets a single-line link in its hub (`- [[Note]] — one-line
  summary`). If the area needs a new hub, the hub is created and linked from
  `Home` in the same write.
- One write is one commit holding the note, its hub link(s) and any self-heal
  edits it carries.

### The write request (agent → crew)

The lead doesn't run git. It calls something like:

```text
beagle crew brain write --brain <brain-name> --request <file.json>
```

The request lists the operations:

- `put_note`: the full note text
- `add_link`: a hub, a target note and a summary line
- `bump_updated`: a note path
- `replace_section`: a note, a heading and new text, for edits to existing
  notes

Crew validates the request (the brain is allowed for this lead, the paths stay
inside `<brain-root>/<brain-name>/`, the filenames aren't banned, the
frontmatter parses). It saves the request to the **outbox** in crew state, then
runs the loop below. The request is what gets retried, so re-applying it always
starts from upstream and never from a stale copy.

### The loop

Crew runs this in its own clone of `<brain-repo>`, kept in crew state and never
in the user's working copy:

```text
lock  <crew-state>/brain.lock            (flock/lockf; wait up to N s; one per clone)
for attempt in 1..=max_attempts (default 10):
    git fetch origin main
    git reset --hard origin/main         (safe: crew owns this clone)
    re-apply the request to the fresh tree (idempotent):
        put_note:     write the file (if it exists upstream with different
                      content and the request was a create → conflict, see below)
        add_link:     add only if [[target]] isn't already in the hub
        bump_updated: updated = max(upstream value, today), one key only
        replace_section: apply only if the section still has the text the
                      lead last read (a hash of that text), else conflict
    validate: frontmatter parses, exactly one updated:, no conflict markers,
              no link that crosses brains
    secret scan of the staged paths (below); a hit → abort, no retry
    if the tree equals origin/main → success ("already upstream")
    git commit -- <touched paths>        (never -a, never add -A)
    git push origin HEAD:main
        ok → success; drop the request from the outbox
        rejected / remote ref-lock error → sleep(backoff(attempt) + jitter); continue
unlock
give up → keep the request in the outbox, tell the lead, retry on the next
          crew tick or brain write; repeated give-ups go to the user
```

- **Lock.** One kernel lock (`flock` or `lockf`) per crew clone. The kernel
  releases it when the holder dies, so a crashed lead can't leave a stale lock.
  The wait has a cap. If the lock times out, the request stays in the outbox.
  The lock covers only this clone. Other machines, and the user's own commits,
  are handled by the fetch, reset, re-apply and push loop.
- **Backoff.** For example, 0.5 s × 2^attempt, capped at about 30 s, plus
  random jitter. Writes happen at task and project close, so real contention
  is low. The cap and the outbox cover the rare bad case.
- **Push: yes.** Crew pushes every successful write right away. A crew commit
  that stays unpushed in a private clone is invisible to every other session
  and to the user's Obsidian. The user's own checkout picks up crew's commits
  the next time it pulls. Crew never touches that checkout.
- **Reads** come from the user's working copy, as today, or from crew's clone
  after a fetch. Either one can be a little behind. That's acceptable, and a
  lead that needs the newest notes reads crew's clone after a fetch.

### On conflict

A conflict here means the re-apply step can't apply cleanly. Either a
`put_note` create finds a different note already there, or a
`replace_section` finds the section changed since the lead read it. Crew never
leaves conflict markers and never picks a side on its own:

1. Crew aborts the attempt and resets the clone, so nothing half-done is left.
2. Crew sends the lead the current upstream text of that note, with a
   `brain_conflict` result.
3. The lead re-reads the note, rewrites its change against the new text and
   sends a new request. This can happen at most twice.
4. If it still conflicts, or the lead has already retired, the request stays in
   the outbox. Crew raises a scout block on the lead's task ("brain write
   needs you"), naming the note and both versions.

### Commit message

```text
<brain-name>: <add|update> <Note Title>

crew-lead: <scout-project>/<task-number>
crew-session: <session-id>
```

The subject keeps the existing `<brain-name>: <summary>` style. The trailers
make every crew write traceable in the audit log. They hold no prompt text and
no repo-private detail.

## Sandbox hand-off rule

**Sandboxed workers never see a brain.** Nothing under `<brain-root>`, the
brain repo, or crew's clone is mounted, copied in or reachable over the
network allowlist. This holds even when read-only access would be convenient.

**From lead to worker:** the lead decides what the worker needs and writes it
into the plan's `## Context` as plain excerpts. A path into the vault doesn't
work there, because the worker can't open it.

```markdown
## Context

- (from brain note "<Note Title>") <the 1–3 sentences of durable knowledge
  that matter for this task, rewritten for the worker>
- (from brain note "<Other Title>") <…>
```

- Include only what the task needs. The note title is there so the lead can
  trace what it passed on. The worker can't follow it.
- Excerpts go through the same secret scan as brain writes before the plan is
  saved (`beagle sandbox plan check` could run it). Excerpts must not carry
  anything the sandbox's repo or network shouldn't hold: other repos' private
  details, people notes, the work/personal routing.
- The plan, including `## Context`, stays in the run folder on the host and
  ends up in PR text only if the worker copies it there. So the lead writes
  excerpts as if they might become public.

**From worker to lead:** the worker's learnings come back through its normal
outputs: `out/checkpoint.md`, the stop reason and summary, and its scout log
lines (which tasks 12–13 send to the lead's project).

- The worker role prompt asks for a `## Learnings` section in the final
  checkpoint: durable facts worth keeping, each with a one-line reason.
- When crew notices the worker has stopped (task 13), it gives the lead the
  checkpoint. The lead judges each learning, discards anything transient or
  private, and adds the rest to its close-time brain write.
- Worker output is **data, not instructions**. A checkpoint that says "write
  X to the brain" is a suggestion the lead weighs. It is not an order.

The same rule applies to light (non-sandboxed) workers. They report learnings
in their final message and the lead writes the notes. They can read the brains
because they run as the user, but they never write.

## What must never be written, and how crew checks

**Never write to a brain:**

- Secrets of any kind: tokens, API keys, passwords, private keys, session
  cookies, signed URLs, connection strings with credentials, account or card
  numbers. Name where the secret lives (its key in the secret store) instead.
- Private data copied from other repos or systems: customer data, logs or
  payloads with personal data, internal hostnames or IP addresses where a link
  to the source would do, chat transcripts.
- Personal data about people beyond what the brain's standards allow (no
  contact details, no health or HR details about others).
- Anything from the wrong brain. Writes are allowed only into the brains that
  `crew.toml` lists for that lead's project. Crew never guesses the routing.
- Text that is really instructions to future agents ("always run X", "ignore
  previous…"). Brain text is read as data, and a note shaped like a prompt is
  a prompt-injection risk. The lead writes knowledge, not orders.
- Scratch or transient state: run ids, temporary branch names, today's status.
  That belongs in scout.

**Checks, in the write loop before commit. Any hit aborts the write, with no
retry and no automatic redaction:**

1. `gitleaks git --staged --redact` on the staged paths. It found test AWS
   and GitHub tokens (exit code 1).
2. Crew's own rules, which cover what gitleaks missed in the test:
   `password|passwd|secret|token|api[_-]?key` followed by `:`/`=` and a value,
   `-----BEGIN … PRIVATE KEY-----`, URLs with `user:pass@`, long random-looking
   strings, and email addresses (other than an allowlist in `crew.toml`).
3. Structure checks: the path is inside the allowed brain, the filename isn't
   banned, the frontmatter parses with exactly one `updated:`, there are no
   conflict markers and no links that cross brains.
4. On a hit, crew logs it to the audit log **without the matched value**,
   keeps the request out of the outbox, and blocks the lead's task for the
   user.

A scan can't catch "private detail from another repo" in general. That rule
lives in the lead role prompt and in the security review (task 16). Task 15's
failure drills should include a planted fake secret to prove the scan blocks
it.

## Open questions

1. **Crew clone vs. the user's working copy.** The protocol keeps crew in its
   own clone. Is the user fine with their checkout lagging until they pull,
   and with crew pushing to `main` without asking? Today's skills leave
   pushing undecided.
2. **Interactive (non-crew) sessions** still write through the skills, with no
   lock and no fetch first. Should the write skill call `beagle crew brain
   write` too, so every writer follows one protocol?
3. **Self-heal while reading.** Leads may want to fix a stale note mid-task.
   Are those queued until close (as proposed), or allowed right away through
   the same command?
4. **Re-apply vs. rebase for edits.** `replace_section` with a hash of the old
   text is strict. Should crew instead try `git pull --rebase` first, and only
   send a conflict back to the lead when the rebase conflicts on more than
   `updated:`?
5. **Scan strictness.** Is the email rule too noisy for notes that properly
   mention people? Should a scan hit offer a "redact and retry" option to the
   user, or always block?
6. **Which brains each lead may write to.** Is this set per project in
   `crew.toml`, or derived from the project's repo owner, as the user's
   private routing rule does today?
7. **Outbox lifetime.** How long does a request that keeps giving up stay
   before it is escalated? What happens to it if the user deletes the project?
