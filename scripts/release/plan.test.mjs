// Unit tests for the release-planning rules:
//   node --test scripts/release/plan.test.mjs
import assert from "node:assert/strict";
import { readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import {
  appVersions,
  bumpFromLabels,
  bumpVersion,
  changedApps,
  isReleaseRelevant,
  isUnknownBefore,
  planApp,
  readVersion,
  toOutputs,
} from "./lib.mjs";

test("app paths release only their app", () => {
  assert.deepEqual(changedApps(["tandem/desktop/src/App.tsx"]), ["tandem"]);
  assert.deepEqual(changedApps(["rca/desktop/src/App.tsx", "agent/desktop/Cargo.lock"]), [
    "rca",
    "workflows",
  ]);
  assert.deepEqual(changedApps(["scout/tui/src/lib.rs"]), ["cli"]);
  // The iPhone app isn't linked into beagle and has no release of its own.
  assert.deepEqual(changedApps(["ios/Beagle/BeagleApp.swift", "ios/Beagle.xcodeproj/project.pbxproj"]), []);
  // Nor is BeagleKit, the Swift package under utils/.
  assert.deepEqual(changedApps(["utils/swift/Package.swift", "utils/swift/Sources/BeagleAPI/BeagleAPI.swift"]), []);
  // The cli app lives in beagle/ (APPS.cli.dir).
  assert.deepEqual(changedApps(["beagle/Cargo.toml"]), ["cli"]);
  assert.deepEqual(changedApps(["beagle/src/main.rs", "beagle/serve/src/lib.rs"]), ["cli"]);
});

test("shared inputs release every app", () => {
  const all = ["tandem", "rca", "workflows", "cli"];
  assert.deepEqual(changedApps(["utils/src/fs.rs"]), all);
  assert.deepEqual(changedApps(["utils/tui/src/widgets.rs"]), all);
  assert.deepEqual(changedApps(["rust-toolchain.toml"]), all);
  // The one root workspace: its manifest and lockfile build every app.
  assert.deepEqual(changedApps(["Cargo.toml"]), all);
  assert.deepEqual(changedApps(["Cargo.lock"]), all);
});

test("crates the unified cli links in release it too", () => {
  assert.deepEqual(changedApps(["rca/tui/src/main.rs"]), ["rca", "cli"]);
  assert.deepEqual(changedApps(["rca/tui/Cargo.toml"]), ["rca", "cli"]);
  assert.deepEqual(changedApps(["tandem/tui/src/lib.rs"]), ["tandem", "cli"]);
  assert.deepEqual(changedApps(["tandem/lib/core/src/diff.rs"]), ["tandem", "cli"]);
  assert.deepEqual(changedApps(["tandem/tui/Cargo.toml"]), ["tandem", "cli"]);
  // Linked through tandem-cli's review TUI.
  assert.deepEqual(changedApps(["tandem/lib/queue/src/lib.rs"]), ["tandem", "cli"]);
  assert.deepEqual(changedApps(["tandem/lib/cache/src/store.rs"]), ["tandem", "cli"]);
  assert.deepEqual(changedApps(["tandem/lib/github/src/client.rs"]), ["tandem", "cli"]);
  // `beagle rca agentd` and `beagle agent`.
  assert.deepEqual(changedApps(["rca/daemon/src/lib.rs"]), ["rca", "cli"]);
  assert.deepEqual(changedApps(["rca/lib/agent/src/lib.rs"]), ["rca", "cli"]);
  assert.deepEqual(changedApps(["rca/daemon/Cargo.toml"]), ["rca", "cli"]);
  assert.deepEqual(changedApps(["agent/tui/src/lib.rs"]), ["workflows", "cli"]);
  assert.deepEqual(changedApps(["agent/lib/core/src/state.rs"]), ["workflows", "cli"]);
  assert.deepEqual(changedApps(["agent/deploy/com.agentd.daemon.plist"]), ["workflows", "cli"]);
  assert.deepEqual(changedApps(["agent/scripts/build-notifier.sh"]), ["workflows", "cli"]);
  assert.deepEqual(changedApps(["agent/tui/Cargo.toml"]), ["workflows", "cli"]);
  // The parts of those apps the cli does not link stay theirs alone.
  assert.deepEqual(changedApps(["rca/desktop/src-tauri/src/lib.rs"]), ["rca"]);
  assert.deepEqual(changedApps(["tandem/lib/agents/src/runner.rs"]), ["tandem"]);
  assert.deepEqual(changedApps(["agent/desktop/src/App.tsx"]), ["workflows"]);
  assert.deepEqual(changedApps(["agent/examples/demo/fanout.yaml"]), ["workflows", "cli"]);
  // Embedded by `beagle agent examples`, prompts and job purposes included.
  assert.deepEqual(changedApps(["agent/examples/recap/prompts/recap-write/00-recap.md"]), ["cli"]);
  assert.deepEqual(changedApps(["agent/scripts/agentman"]), ["workflows"]);
  assert.deepEqual(changedApps(["tandem/desktop/src-tauri/Cargo.lock"]), ["tandem"]);
  // Their docs don't release anything.
  assert.deepEqual(changedApps(["rca/tui/README.md", "tandem/tui/NOTES.md"]), []);
});

test("docs-only changes never release", () => {
  assert.equal(isReleaseRelevant("tandem", "tandem/README.md"), false);
  assert.equal(isReleaseRelevant("rca", "rca/docs/arch.txt"), false);
  assert.equal(isReleaseRelevant("rca", "rca/desktop/AGENTS.md"), false);
  assert.equal(isReleaseRelevant("tandem", "utils/README.md"), false);
  assert.deepEqual(changedApps(["docs/RELEASING.md", "README.md", "AGENTS.md"]), []);
});

test("embedded markdown releases the apps that embed it", () => {
  assert.deepEqual(changedApps(["skills/beagle/SKILL.md"]), ["rca", "cli"]);
  assert.deepEqual(changedApps(["skills/beagle-review/SKILL.md"]), ["rca", "cli"]);
  assert.deepEqual(changedApps(["skills/beagle-review-pr/SKILL.md"]), ["rca", "cli"]);
  assert.deepEqual(changedApps(["skills/beagle-create-issue/SKILL.md"]), []);
  assert.deepEqual(changedApps(["recap/tui/docs/AGENT_GUIDE.md"]), ["cli"]);
  assert.deepEqual(changedApps(["standup/tui/docs/AGENT_GUIDE.md"]), ["cli"]);
  assert.deepEqual(changedApps(["digest/tui/docs/AGENT_GUIDE.md"]), ["cli"]);
  assert.deepEqual(changedApps(["scout/tui/skills/scout/SKILL.md"]), ["cli"]);
  assert.deepEqual(changedApps(["beagle/README.md", "beagle/AGENTS.md", "beagle/docs/x.txt"]), []);
});

test("repo tooling outside the apps does not release", () => {
  assert.deepEqual(
    changedApps([".github/workflows/release.yml", "scripts/release/plan.mjs", "website/x.ts"]),
    [],
  );
  // A nested docs/ directory below the app root still releases.
  assert.equal(isReleaseRelevant("rca", "rca/web/docs/page.astro"), true);
  // Prefix match must be on a whole path segment.
  assert.equal(isReleaseRelevant("rca", "rcadir/x.rs"), false);
});

test("an app's formula template or cask releases that app", () => {
  assert.deepEqual(changedApps(["packaging/homebrew/Formula/beagle-rca.rb.tmpl"]), ["rca"]);
  assert.deepEqual(changedApps(["packaging/homebrew/Formula/beagle.rb.tmpl"]), ["cli"]);
  assert.deepEqual(
    changedApps(["packaging/homebrew/Formula/beagle-workflows.rb.tmpl"]),
    ["workflows"],
  );
  assert.deepEqual(changedApps(["packaging/homebrew/Casks/beagle-tandem.rb"]), ["tandem"]);
  assert.deepEqual(changedApps(["packaging/homebrew/Casks/beagle-agentdesk.rb"]), ["workflows"]);
});

test("every formula template and cask belongs to exactly one app", () => {
  // A new one must be added to PACKAGING_FILES, or editing it releases nothing.
  const root = join(dirname(fileURLToPath(import.meta.url)), "..", "..");
  for (const dir of ["Formula", "Casks"]) {
    for (const name of readdirSync(join(root, "packaging/homebrew", dir))) {
      const path = `packaging/homebrew/${dir}/${name}`;
      assert.equal(changedApps([path]).length, 1, path);
    }
  }
});

test("unknown before SHAs", () => {
  assert.equal(isUnknownBefore(""), true);
  assert.equal(isUnknownBefore(undefined), true);
  assert.equal(isUnknownBefore("0000000000000000000000000000000000000000"), true);
  assert.equal(isUnknownBefore("d9759cd"), false);
});

test("labels pick the bump, patch by default", () => {
  assert.equal(bumpFromLabels([]), "patch");
  assert.equal(bumpFromLabels(["bug", "release:patch"]), "patch");
  assert.equal(bumpFromLabels(["release:minor"]), "minor");
  assert.equal(bumpFromLabels(["release:minor", "release:major"]), "major");
});

test("semver bumps", () => {
  assert.equal(bumpVersion("0.29.0", "patch"), "0.29.1");
  assert.equal(bumpVersion("0.29.7", "minor"), "0.30.0");
  assert.equal(bumpVersion("1.9.9", "major"), "2.0.0");
  assert.throws(() => bumpVersion("1.0", "patch"));
});

test("tag versions sort numerically and ignore other apps", () => {
  const tags = [
    "beagle-rca-v0.9.0",
    "beagle-rca-v0.10.0",
    "beagle-rca-v0.10.0-rc.1",
    "beagle-rca-latest",
    "beagle-tandem-v5.0.0",
    "v1.0.0",
  ];
  assert.deepEqual(appVersions("rca", tags), ["0.10.0", "0.9.0"]);
});

test("reads every kind of version file", () => {
  assert.equal(readVersion("json", '{"productName":"Tandem","version":"0.0.1"}'), "0.0.1");
  const pkg =
    '[package]\nname = "beagle"\nversion = "0.29.0"\n\n[dependencies]\nx = { version = "1" }\n';
  assert.equal(readVersion("cargo-package", pkg), "0.29.0");
  const ws = '[workspace]\nmembers = []\n\n[workspace.package]\nversion = "0.1.0"\n';
  assert.equal(readVersion("cargo-workspace", ws), "0.1.0");
  assert.throws(() => readVersion("cargo-workspace", pkg));
});

const base = {
  app: "rca",
  changed: true,
  headTags: [],
  allTags: [],
  labels: [],
  stale: false,
  fileVersion: "0.29.0",
};

test("cli versions come from its workspace manifest and tag as beagle-cli", () => {
  const ws = '[workspace]\nmembers = ["crates/*"]\n\n[workspace.package]\nversion = "0.1.0"\n';
  assert.equal(readVersion("cargo-workspace", ws), "0.1.0");
  const p = planApp({ ...base, app: "cli", fileVersion: "0.1.0" });
  assert.deepEqual([p.action, p.tag], ["first", "beagle-cli-v0.1.0"]);
  const allTags = ["beagle-cli-v0.1.0", "beagle-rca-v0.29.9"];
  assert.equal(planApp({ ...base, app: "cli", allTags }).tag, "beagle-cli-v0.1.1");
});

test("first release uses the version file", () => {
  const p = planApp(base);
  assert.equal(p.action, "first");
  assert.equal(p.tag, "beagle-rca-v0.29.0");
  assert.throws(() => planApp({ ...base, fileVersion: "next" }));
});

test("later releases bump the highest tag by label", () => {
  const allTags = ["beagle-rca-v0.29.0", "beagle-rca-v0.29.3", "beagle-tandem-v9.0.0"];
  assert.equal(planApp({ ...base, allTags }).tag, "beagle-rca-v0.29.4");
  assert.equal(planApp({ ...base, allTags, labels: ["release:minor"] }).version, "0.30.0");
});

test("a tag at HEAD is reused, even when stale or unchanged", () => {
  const headTags = ["beagle-rca-v0.29.3", "beagle-tandem-v0.0.4"];
  const p = planApp({ ...base, headTags, changed: false, stale: true });
  assert.deepEqual([p.action, p.version], ["reuse", "0.29.3"]);
});

test("unchanged or stale apps skip", () => {
  assert.equal(planApp({ ...base, changed: false }).release, false);
  assert.equal(planApp({ ...base, stale: true }).release, false);
});

test("outputs carry one block per app plus any", () => {
  const out = toOutputs([planApp(base), planApp({ ...base, app: "tandem", changed: false })]);
  assert.deepEqual(out, [
    "rca=true",
    "rca_version=0.29.0",
    "rca_tag=beagle-rca-v0.29.0",
    "tandem=false",
    "tandem_version=",
    "tandem_tag=",
    "any=true",
  ]);
});
