---
title: Keychain Storage
tags: [architecture, security, keychain, macos]
created: 2026-12-17
updated: 2026-12-17
---

# Keychain Storage

Long-lived secrets that `beagle` needs on the Mac go in the macOS
Keychain, not in files. The store is `beagle_utils::keychain`
(`utils/src/keychain.rs`), and it has one unusual design choice: it reads
and writes items through Apple's `/usr/bin/security` tool instead of the
Security framework. This note explains why. Part of [[Architecture]];
back to [[Home]].

## Who uses it

| Caller | What it keeps |
|---|---|
| `beagle serve secrets sync` | The APNs push key, key id and team id ([[Push Notifications]]) |
| `beagle sandbox auth set-claude` | The Claude token sandboxed agents use |
| `beagle sandbox auth set-github` | The sandbox GitHub identity's credentials |
| `beagle sandbox auth set-aws` | The one long-lived AWS key that can assume the read-only role |

Each caller has one service name for its items plus a "legacy" name that
older builds used (see the `SERVICE` / `LEGACY_SERVICE` constants next to
each caller). One generic-password item per account.

## The problem: ad-hoc signed builds

`beagle` is **ad-hoc signed**. To the Keychain, every build is a
different app. An item the Security framework creates is bound to the
build that created it (its access list and partition list name that
build's code hash). So after `beagle update` or `brew upgrade`:

- the next build's read fails (`errSecAuthFailed`), or
- the Keychain shows an "allow access" dialog, which hangs a detached
  process (a launchd service has nobody to click it).

`security add-generic-password -A` doesn't fix it: the partition list
still shuts out ad-hoc builds.

## The fix: let `/usr/bin/security` own the items

```text
 beagle (any build) ── security -i  (stdin: add-generic-password … -w <base64>) ──▶ item
 beagle (any build) ── security find-generic-password -s <service> -a <account> -w ──▶ base64 ──▶ value
```

`/usr/bin/security` creates the item, so it is the app the item trusts.
It is the same Apple-signed binary across every `beagle` upgrade, so
reads never ask.

Details that matter:

- **Secrets go in on stdin**, never on a command line where `ps` could
  see them. Writes use `security -i`, which reads commands from stdin.
- **Values are base64-encoded.** `security … -w` prints values that
  contain a newline (a PEM key, say) as hex, so raw values would read back
  ambiguously.
- **Nothing `security` prints to stderr is kept.** On a bad command it
  echoes the line back, secret included.
- **Every call has a deadline** (`utils/src/keychain/security.rs`), so a
  locked Keychain that wants a click fails fast instead of hanging.
- **Names are checked** to be plain (letters, digits, `.-_`) before they
  go on a `security -i` line, and over-long values are refused instead of
  being cut.

## Migrating old items

Older builds stored items through the framework under the legacy service
name. New items use a new name, so `security` is never pointed at an old
item (reading one through it would show a dialog).

```text
 read <service>/<account>
   found ──▶ decode, done
   missing ──▶ read the legacy item through the framework (no dialog by default)
       same build that made it ──▶ value; copy it to <service>; delete the legacy item
       other build ──▶ "needs approval": store the secret again, once
```

After that one re-store, later upgrades keep the item readable. Reads of
legacy items may show a dialog only when the caller opts in for a person
at a terminal (for example `beagle serve install` lets the Keychain ask
once). The serve service itself never asks: push stays off with a log line
instead.

## Trade-off

Any process running as the user can read these items through
`security`. It could already run `beagle` to the same effect, so this adds
no new exposure. Off macOS there is no Keychain: reads find nothing and
writes fail with a message naming where the secret should go instead.

## Related

- [[Security Model]]: where the Keychain fits in the bigger picture.
- [[Secrets and Signing]]: secrets in CI and release signing.
- [[sandbox]]: the identities sandbox runs mint from these items.
