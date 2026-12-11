+++
title = "fix-retry"
toolchains = ["rust"]
# Optional: Claude Code's model and effort for every round (default: Claude Code's own).
# model = "sonnet"
# effort = "high"
created = "2026-12-10T15:00:00Z"
+++

## Goal

The HTTP client in `acme/widgets` retries 502, 503 and 504 responses up to
five times with exponential backoff and jitter, instead of failing on the
first one, and the retry policy is configurable per client.

## Repo

acme/widgets, base main

## Context

- `src/client.rs` holds the client; every request goes through `Client::send`.
- `docs/http.md` describes the current (no-retry) behaviour; update it.
- PR #42 tried a fixed one-second delay and was closed: reviewers want
  backoff with jitter and a cap.
- Tests use the fake server in `tests/support/server.rs`.

## Done when

- [ ] `cargo test -p widgets-client`
- [ ] `cargo clippy -p widgets-client -- -D warnings`
- [ ] A test shows three 503s then a 200 ends in success after three retries
- [ ] `docs/http.md` documents the retry policy and its defaults

## May

- Add `rand` as a dependency of `widgets-client` for jitter.
- Read the crate docs on docs.rs.

## May not

- Change the public signature of `Client::send`.
- Add any other new dependency.

## Stop when

- The fix needs a breaking change to the public API.
- The fake server can't return a status sequence without a rewrite.

## PRs

- 01-retry-policy: a `RetryPolicy` type with backoff, jitter and a cap, unit-tested
- 02-client-retries: `Client::send` retries through the policy, with the fake-server test
- 03-docs: `docs/http.md` describes the policy and its defaults

## Network

docs.rs, static.crates.io

## Budget

2h wall clock, 15 iterations, $10, the default memory and CPUs
