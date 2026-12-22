#!/usr/bin/env node
// Coverage collection and reporting for every gate (docs/TESTING.md,
// Coverage). Report only: this script never fails a gate over a number. It
// exits non-zero only on bad usage or unreadable input, and its callers run
// it as `|| true`-style best effort.
//
//   node scripts/ci/coverage.mjs rust <workspace-dir> <lcov.info> --out <json> [--packages "a b"]
//   node scripts/ci/coverage.mjs vitest <app-dir> <coverage-summary.json> --out <json>
//   node scripts/ci/coverage.mjs xccov <dir> <xccov-report.json> --out <json>
//   node scripts/ci/coverage.mjs summary <json> [--baseline <main's json>]
//
// The collectors write the shared shape (coverage-lib.mjs) and print its
// table; `summary` prints the table with the change vs main, for the job
// summary (.github/actions/coverage-report). --packages names the cargo
// packages whose tests ran (a partial, affected-only run); omitted = all.
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { renderSummary, rustUnits, vitestUnit, xccovUnits } from "./coverage-lib.mjs";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const usage =
  'usage: coverage.mjs (rust|vitest|xccov) <dir> <input> --out <json> [--packages "a b"] | summary <json> [--baseline <json>]';

function parseArgs(argv) {
  const opts = { pos: [], out: null, packages: null, baseline: null };
  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--out") opts.out = argv[++i];
    else if (arg === "--packages") opts.packages = argv[++i].split(/\s+/).filter(Boolean);
    else if (arg === "--baseline") opts.baseline = argv[++i];
    else opts.pos.push(arg);
  }
  return opts;
}

const readJson = (path) => JSON.parse(readFileSync(path, "utf8"));

/** [{ name, dir }] for every package of the cargo workspace at `ws`. */
function cargoPackages(ws) {
  const meta = JSON.parse(
    execFileSync("cargo", ["metadata", "--no-deps", "--format-version", "1", "--locked"], {
      cwd: join(root, ws),
      encoding: "utf8",
      maxBuffer: 64 * 1024 * 1024,
    }),
  );
  return meta.packages.map((p) => ({ name: p.name, dir: dirname(p.manifest_path) }));
}

function collect(kind, dir, input, opts) {
  if (kind === "rust") {
    const readSource = (path) => (existsSync(path) ? readFileSync(path, "utf8") : null);
    const units = rustUnits(
      readFileSync(input, "utf8"),
      cargoPackages(dir),
      opts.packages,
      readSource,
    );
    return { title: `rust (${dir})`, partial: opts.packages != null, units };
  }
  if (kind === "vitest") {
    return {
      title: `vitest (${dir})`,
      partial: false,
      units: { [dir]: vitestUnit(readJson(input)) },
    };
  }
  if (kind === "xccov") {
    const note =
      dir === "ios"
        ? "The app's number counts its unit and UI tests together (decision: the UI tests count)."
        : "Libraries are measured by their unit tests. The floors in standards/swift/coverage.json are a separate, failing check.";
    return {
      title: `swift (${dir})`,
      partial: false,
      note,
      units: xccovUnits(readJson(input), dir === "ios"),
    };
  }
  throw new Error(usage);
}

function main(argv) {
  const opts = parseArgs(argv);
  const [kind, ...rest] = opts.pos;
  if (kind === "summary") {
    if (rest.length !== 1) throw new Error(usage);
    const baseline = opts.baseline && existsSync(opts.baseline) ? readJson(opts.baseline) : null;
    process.stdout.write(renderSummary(readJson(rest[0]), baseline));
    return;
  }
  const [dir, input] = rest;
  if (!dir || !input || !opts.out) throw new Error(usage);
  const cov = collect(kind, dir.replace(/\/+$/, ""), input, opts);
  mkdirSync(dirname(opts.out), { recursive: true });
  writeFileSync(opts.out, `${JSON.stringify(cov, null, 2)}\n`);
  process.stdout.write(renderSummary(cov));
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  try {
    main(process.argv.slice(2));
  } catch (e) {
    console.error(`coverage.mjs: ${e.message}`);
    process.exit(2);
  }
}
