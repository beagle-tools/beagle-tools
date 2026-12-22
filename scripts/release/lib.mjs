// Pure release-planning logic (no git, no network) so it can be unit tested.
// plan.mjs wires it to git/gh. The rules are the release contract in
// docs/RELEASING.md — change both together.

/**
 * Apps that release, where each one's first version comes from, and its
 * folder (`dir`, default: the app key). The keys are release names (tags,
 * mirrors, updaters), so they stay when a folder moves (docs/LAYOUT.md).
 */
export const APPS = {
  tandem: { versionFile: "tandem/desktop/src-tauri/tauri.conf.json", kind: "json" },
  rca: { versionFile: "rca/tui/Cargo.toml", kind: "cargo-package" },
  // `beagle agent`'s stack (agent/); the key stays for its tags and updaters.
  workflows: { dir: "agent", versionFile: "agent/tui/Cargo.toml", kind: "cargo-package" },
  // The unified `beagle` command (beagle/), which links rca (and its daemon),
  // tandem-cli and the agentd stack in.
  cli: { dir: "beagle", versionFile: "beagle/Cargo.toml", kind: "cargo-package" },
};

/** Paths compiled into every app: a change here releases all of them. */
const SHARED_PREFIXES = ["utils/"];
/** Under a shared prefix but compiled into no released app (BeagleKit, Swift). */
const NOT_RELEASED_PREFIXES = ["utils/swift/"];
// The root Cargo workspace builds every app (or the crates its desktop shell
// path-depends on), so its manifest and lockfile release them all.
const SHARED_FILES = new Set(["rust-toolchain.toml", "Cargo.toml", "Cargo.lock"]);
/**
 * Files an app embeds with include_str!, so they release it even though
 * they are markdown. Checked before the `.md` exclusion.
 */
const RCA_SKILLS = ["skills/beagle/", "skills/beagle-review/", "skills/beagle-review-pr/"];
const EMBEDDED_PREFIXES = {
  rca: RCA_SKILLS,
  cli: [
    ...RCA_SKILLS,
    "recap/tui/docs/",
    "standup/tui/docs/",
    "digest/tui/docs/",
    "scout/tui/skills/",
    // `beagle agent examples install` (agent/tui/src/examples/files.rs).
    "agent/examples/",
  ],
};
/**
 * Each app's own Homebrew formula template and casks. Release CI renders and
 * pushes them to the tap only when the app releases, so a change to one must
 * release its app or it never reaches users.
 */
const PACKAGING_FILES = {
  tandem: new Set(["packaging/homebrew/Casks/beagle-tandem.rb"]),
  rca: new Set([
    "packaging/homebrew/Formula/beagle-rca.rb.tmpl",
    "packaging/homebrew/Casks/beagle-rca-desktop.rb",
  ]),
  workflows: new Set([
    "packaging/homebrew/Formula/beagle-workflows.rb.tmpl",
    "packaging/homebrew/Casks/beagle-agentdesk.rb",
  ]),
  cli: new Set(["packaging/homebrew/Formula/beagle.rb.tmpl"]),
};
/**
 * Code outside `<app>/` that an app compiles in (path dependencies on
 * another app's crates). The `.md` exclusion still applies.
 */
export const LINKED_PREFIXES = {
  // Every local crate `beagle` links (scripts/release/linked.test.mjs keeps
  // this in step with the Cargo.toml files).
  cli: [
    // Tools in their own folders (docs/LAYOUT.md).
    "scout/tui/",
    "recap/",
    "standup/",
    "digest/",
    "server-mode/",
    "sandbox/",
    "crew/",
    "rca/tui/",
    // `beagle rca agentd`: the daemon and the engine it hosts.
    "rca/daemon/",
    "rca/lib/agent/",
    "tandem/tui/",
    "tandem/lib/core/",
    "tandem/lib/queue/",
    "tandem/lib/cache/",
    "tandem/lib/github/",
    // `beagle agent`: the whole agentd stack, plus what agentctl embeds.
    "agent/tui/",
    "agent/daemon/",
    "agent/lib/",
    "agent/deploy/",
    "agent/assets/notify/",
  ],
};
/** Files outside `<app>/` that a linked crate embeds. */
const LINKED_FILES = {
  cli: new Set(["agent/scripts/build-notifier.sh"]),
};

const ZERO_SHA = /^0+$/;
const SEMVER = /^(\d+)\.(\d+)\.(\d+)$/;

/** True when `before` can't be diffed against (first push, force push). */
export function isUnknownBefore(before) {
  return !before || ZERO_SHA.test(before);
}

/**
 * Whether a changed path should release `app`. Docs-only changes never do:
 * `**\/*.md` and `<dir>/docs/**` are excluded everywhere, except for files
 * an app embeds (EMBEDDED_PREFIXES).
 */
export function isReleaseRelevant(app, path) {
  if (NOT_RELEASED_PREFIXES.some((p) => path.startsWith(p))) return false;
  if (PACKAGING_FILES[app]?.has(path)) return true;
  if ((EMBEDDED_PREFIXES[app] ?? []).some((p) => path.startsWith(p))) return true;
  if (path.endsWith(".md")) return false;
  if (SHARED_FILES.has(path)) return true;
  if (SHARED_PREFIXES.some((p) => path.startsWith(p))) return true;
  if (LINKED_FILES[app]?.has(path)) return true;
  if ((LINKED_PREFIXES[app] ?? []).some((p) => path.startsWith(p))) return true;
  const dir = APPS[app]?.dir ?? app;
  if (!path.startsWith(`${dir}/`)) return false;
  return !path.startsWith(`${dir}/docs/`);
}

/** The apps any of `paths` releases, in APPS order. */
export function changedApps(paths) {
  return Object.keys(APPS).filter((app) => paths.some((p) => isReleaseRelevant(app, p)));
}

export function parseSemver(version) {
  const m = SEMVER.exec(version);
  if (!m) return null;
  return m.slice(1, 4).map(Number);
}

export function compareSemver(a, b) {
  const pa = parseSemver(a);
  const pb = parseSemver(b);
  for (let i = 0; i < 3; i += 1) {
    if (pa[i] !== pb[i]) return pa[i] - pb[i];
  }
  return 0;
}

/** `release:major` > `release:minor` > patch (the default). */
export function bumpFromLabels(labels) {
  if (labels.includes("release:major")) return "major";
  if (labels.includes("release:minor")) return "minor";
  return "patch";
}

export function bumpVersion(version, bump) {
  const parsed = parseSemver(version);
  if (!parsed) throw new Error(`not a semver version: "${version}"`);
  const [maj, min, pat] = parsed;
  if (bump === "major") return `${maj + 1}.0.0`;
  if (bump === "minor") return `${maj}.${min + 1}.0`;
  if (bump === "patch") return `${maj}.${min}.${pat + 1}`;
  throw new Error(`unknown bump "${bump}"`);
}

export const tagFor = (app, version) => `beagle-${app}-v${version}`;

/** Versions from `beagle-<app>-vX.Y.Z` tags, highest first. Others ignored. */
export function appVersions(app, tags) {
  const prefix = `beagle-${app}-v`;
  return tags
    .filter((t) => t.startsWith(prefix))
    .map((t) => t.slice(prefix.length))
    .filter((v) => parseSemver(v))
    .sort((a, b) => compareSemver(b, a));
}

/** Reads the app's version out of its version file's text. */
export function readVersion(kind, text) {
  if (kind === "json") return JSON.parse(text).version;
  const section = kind === "cargo-workspace" ? "workspace.package" : "package";
  let inSection = false;
  for (const raw of text.split("\n")) {
    const line = raw.trim();
    if (line.startsWith("[")) {
      inSection = line === `[${section}]`;
      continue;
    }
    const m = inSection && /^version\s*=\s*"([^"]+)"/.exec(line);
    if (m) return m[1];
  }
  throw new Error(`no version in [${section}]`);
}

/**
 * The app's last published release: its highest `beagle-<app>-v*` tag whose
 * GitHub release is published (not a draft). `published` is the set of
 * published tag names; without it every tag counts as published.
 */
export function lastPublished(app, allTags, published) {
  const tags = published ? allTags.filter((t) => published.has(t)) : allTags;
  return appVersions(app, tags)[0] ?? null;
}

/**
 * Tags of the app above its last published version that never got a
 * published release: drafts left by a cancelled or failed run, or bare
 * tags whose draft was never created. A new release reuses their version
 * numbers instead of skipping past them, so they are deleted first.
 */
export function unpublishedAbove(app, allTags, published) {
  if (!published) return [];
  const floor = lastPublished(app, allTags, published);
  return appVersions(app, allTags)
    .filter((v) => !published.has(tagFor(app, v)))
    .filter((v) => floor === null || compareSemver(v, floor) > 0)
    .map((v) => tagFor(app, v));
}

/**
 * Decides one app's release. Order matters:
 *  1. HEAD already tagged for the app -> release that version as-is (re-runs
 *     and manual re-releases), even when nothing changed.
 *  2. Nothing release-relevant changed since the app's last published
 *     release -> skip.
 *  3. main moved past this commit -> skip; the newer push's run releases
 *     everything since the last published release, this commit included.
 *  4. Unpublished tags above the last published release are cleaned up
 *     (`cleanup`), then:
 *  5. No published release yet -> the version file's value.
 *  6. Otherwise bump the last published version by the PRs' labels.
 */
export function planApp({ app, changed, headTags, allTags, published, labels, stale, fileVersion }) {
  const skip = (reason) => ({ app, release: false, action: "skip", reason });
  const existing = appVersions(app, headTags)[0];
  if (existing) {
    return {
      app,
      release: true,
      action: "reuse",
      version: existing,
      tag: tagFor(app, existing),
      reason: "HEAD already tagged",
    };
  }
  if (!changed) return skip("no release-relevant changes");
  if (stale) return skip("main moved past this commit; the newer run releases");
  const cleanup = unpublishedAbove(app, allTags, published);
  const latest = lastPublished(app, allTags, published);
  const note = cleanup.length ? `; replaces unpublished ${cleanup.join(", ")}` : "";
  if (!latest) {
    if (!parseSemver(fileVersion ?? "")) {
      throw new Error(`${app}: version file holds "${fileVersion}", not X.Y.Z`);
    }
    return {
      app,
      release: true,
      action: "first",
      version: fileVersion,
      tag: tagFor(app, fileVersion),
      cleanup,
      reason: `no published release yet; using the version file${note}`,
    };
  }
  const bump = bumpFromLabels(labels);
  const version = bumpVersion(latest, bump);
  return {
    app,
    release: true,
    action: "bump",
    version,
    tag: tagFor(app, version),
    cleanup,
    reason: `${bump} bump from ${latest}${note}`,
  };
}

/** `KEY=value` lines for $GITHUB_OUTPUT, one set per app plus `any`. */
export function toOutputs(plans) {
  const lines = [];
  for (const p of plans) {
    lines.push(`${p.app}=${p.release}`);
    lines.push(`${p.app}_version=${p.version ?? ""}`);
    lines.push(`${p.app}_tag=${p.tag ?? ""}`);
  }
  lines.push(`any=${plans.some((p) => p.release)}`);
  return lines;
}
