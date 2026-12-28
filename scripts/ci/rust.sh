#!/usr/bin/env bash
# The Rust gate for one cargo workspace. CI and `make check` both run this
# script, so a green local run is a green CI run.
#
#   scripts/ci/rust.sh <workspace-dir> [--tests-only]   e.g. . (the root workspace), tandem/desktop/src-tauri
#
# Test selection: with AFFECTED_BASE=<git-ref> set (CI sets it on pull
# requests to origin/<base branch>), `cargo test` runs only the packages the
# change affects — changed packages plus their reverse dependents — as
# computed by scripts/ci/affected.mjs. Unset (push to main, plain `make
# check`) tests the whole workspace. fmt, clippy and doc always cover the
# whole workspace. --tests-only skips them (used by `make test-affected`).
set -euo pipefail

dir=${1:?usage: scripts/ci/rust.sh <workspace-dir> [--tests-only]}
dir=${dir%/}
mode=${2:-}
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root/$dir"

# Tauri's generate_context! refuses to compile when frontendDist is missing.
# This gate checks Rust only (the frontend gate builds the real bundle), so
# an empty placeholder is enough.
while IFS= read -r conf; do
  dist=$(sed -n 's/.*"frontendDist"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$conf")
  [ -n "$dist" ] && mkdir -p "$(dirname "$conf")/$dist"
done < <(find . -maxdepth 2 -name tauri.conf.json -not -path './target/*')

# Sets test_args to the `cargo test` package selection; empty = skip tests.
select_tests() {
  test_args=(--workspace)
  [ -n "${AFFECTED_BASE:-}" ] || return 0
  command -v node >/dev/null 2>&1 || {
    echo "AFFECTED_BASE is set but node is not on PATH (needed by scripts/ci/affected.mjs)" >&2
    exit 1
  }
  local selection
  selection=$(node "$root/scripts/ci/affected.mjs" "$dir" --base "$AFFECTED_BASE")
  if [ "$selection" = all ]; then
    return 0
  fi
  test_args=()
  local pkg
  for pkg in $selection; do test_args+=(-p "$pkg"); done
}

if [ "$mode" != --tests-only ]; then
  echo "==> [$dir] rustfmt"
  cargo fmt --all -- --check
  echo "==> [$dir] clippy (zero warnings)"
  cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
fi

# Tests run once, under cargo-llvm-cov's instrumentation (docs/TESTING.md,
# Coverage): `show-env` sets up the instrumented build, the plain `cargo test`
# below runs every test (doctests included, which `cargo llvm-cov test` skips
# on stable), and `report` turns the profiles into lcov. Coverage is report
# only: a failing test fails the gate, a coverage number never does. Without
# cargo-llvm-cov (a local machine) the tests run uninstrumented; CI always
# has it (.github/workflows/_rust.yml).
slug=rust-$(printf '%s' "$dir" | sed 's#^\.$#root#; s#/#-#g')
cov_dir="$root/target/coverage"
run_tests() {
  if ! cargo llvm-cov --version >/dev/null 2>&1; then
    [ -z "${CI:-}" ] || { echo "FAIL: cargo-llvm-cov is not installed (CI installs it)" >&2; exit 1; }
    echo "    (cargo-llvm-cov not installed: tests run without coverage)"
    cargo test "${test_args[@]}" --all-features --locked
    return
  fi
  local packages=()
  # A partial run reports only the packages whose tests ran.
  [ "${test_args[0]}" = --workspace ] || packages=(--packages "${test_args[*]/#-p/}")
  mkdir -p "$cov_dir"
  (
    # The instrumentation's environment, for this subshell only: clippy and
    # doc below build without it. Its own target dir, as `cargo llvm-cov`
    # uses, because cargo does not notice the instrumenting wrapper and would
    # otherwise mix instrumented and plain builds of the same crate.
    export CARGO_TARGET_DIR="$PWD/target/llvm-cov-target"
    eval "$(cargo llvm-cov show-env --sh 2>/dev/null)"
    cargo llvm-cov clean --workspace
    cargo test "${test_args[@]}" --all-features --locked
    echo "==> [$dir] coverage (report only, never fails the gate)"
    if cargo llvm-cov report --lcov --output-path "$cov_dir/$slug.lcov" &&
      node "$root/scripts/ci/coverage.mjs" rust "$dir" "$cov_dir/$slug.lcov" \
        --out "$cov_dir/$slug.json" ${packages[@]+"${packages[@]}"}; then :; else
      echo "    coverage report failed (report only: the gate does not fail on it)"
    fi
  )
}

select_tests
if [ "${#test_args[@]}" -eq 0 ]; then
  echo "==> [$dir] tests: skipped (no affected package)"
else
  echo "==> [$dir] tests (${test_args[*]})"
  run_tests
fi

if [ "$mode" != --tests-only ]; then
  echo "==> [$dir] docs (zero warnings)"
  RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --all-features --locked
fi
echo "OK: [$dir] rust gate green"
