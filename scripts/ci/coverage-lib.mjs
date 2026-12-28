// The pure half of scripts/ci/coverage.mjs: turns each tool's coverage
// output (cargo-llvm-cov lcov, vitest json-summary, xccov) into one shape
// and renders it as a Markdown table. Coverage is report only: nothing here
// ever decides pass or fail (docs/TESTING.md, Coverage).
//
// The shape every collector writes (target/coverage/<slug>.json):
//
//   { title, partial, note?, units: { <name>: { covered, total, excluded } } }
//
// `covered`/`total` are executable lines; `excluded` counts lines dropped by
// an exclusion marker (Rust only, see excludedLines).

/** Parses an lcov file into Map<sourcePath, Map<line, hits>> (DA records). */
export function parseLcov(text) {
  const files = new Map();
  let current = null;
  for (const raw of text.split("\n")) {
    const line = raw.trim();
    if (line.startsWith("SF:")) {
      current = new Map();
      files.set(line.slice(3), current);
    } else if (line.startsWith("DA:") && current) {
      const [no, hits] = line.slice(3).split(",");
      const n = Number(no);
      // llvm-cov can list a line twice (several regions); a hit anywhere counts.
      current.set(n, Math.max(current.get(n) ?? 0, Number(hits)));
    } else if (line === "end_of_record") {
      current = null;
    }
  }
  return files;
}

/**
 * The lines an exclusion marker removes from the count (1-based): the line
 * holding `LCOV_EXCL_LINE`, and every line from `LCOV_EXCL_START` through
 * `LCOV_EXCL_STOP` inclusive (an unclosed START runs to the end of the file).
 * These are the lcov/grcov markers; only the allowed exclusions may carry
 * them (docs/TESTING.md, Coverage).
 */
export function excludedLines(source) {
  const out = new Set();
  let open = false;
  source.split("\n").forEach((text, i) => {
    const no = i + 1;
    if (text.includes("LCOV_EXCL_START")) open = true;
    if (open || text.includes("LCOV_EXCL_LINE")) out.add(no);
    if (text.includes("LCOV_EXCL_STOP")) open = false;
  });
  return out;
}

/** Covered/total/excluded executable lines of one file. */
export function fileTotals(hits, excluded) {
  const t = { covered: 0, total: 0, excluded: 0 };
  for (const [no, count] of hits) {
    if (excluded.has(no)) {
      t.excluded++;
      continue;
    }
    t.total++;
    if (count > 0) t.covered++;
  }
  return t;
}

/** The package whose directory holds `path` (longest match), or null. */
export function packageFor(path, packages) {
  let best = null;
  let bestLen = -1;
  for (const pkg of packages) {
    const dir = pkg.dir.endsWith("/") ? pkg.dir : `${pkg.dir}/`;
    if (path.startsWith(dir) && dir.length > bestLen) {
      best = pkg;
      bestLen = dir.length;
    }
  }
  return best;
}

function add(units, name, t) {
  const u = (units[name] ??= { covered: 0, total: 0, excluded: 0 });
  u.covered += t.covered;
  u.total += t.total;
  u.excluded += t.excluded;
}

/**
 * Groups an lcov report into one unit per cargo package. `packages` is
 * [{ name, dir }] (cargo metadata, absolute dirs); `selected` limits the
 * units to the packages whose tests ran (null = all of them); `readSource`
 * returns a file's text (for the exclusion markers) or null.
 */
export function rustUnits(lcov, packages, selected, readSource) {
  const units = {};
  for (const name of selected ?? packages.map((p) => p.name)) {
    units[name] = { covered: 0, total: 0, excluded: 0 };
  }
  for (const [path, hits] of parseLcov(lcov)) {
    const pkg = packageFor(path, packages);
    if (!pkg || !(pkg.name in units)) continue;
    const source = readSource(path);
    add(units, pkg.name, fileTotals(hits, source == null ? new Set() : excludedLines(source)));
  }
  return units;
}

/** One unit from vitest's coverage-summary.json (json-summary reporter). */
export function vitestUnit(summary) {
  const { covered, total } = summary.total.lines;
  return { covered, total, excluded: 0 };
}

/**
 * One unit per code target of an `xccov view --report --only-targets --json`
 * report. Test bundles (…Tests) and test-support targets are not code under
 * test. With `appOnly` (an app's report) only the app and its extensions
 * count: the libraries it links get their own report from their package.
 */
export function xccovUnits(report, appOnly = false) {
  const units = {};
  for (const t of report) {
    if (appOnly && !/\.(app|appex)$/.test(t.name)) continue;
    const name = t.name.replace(/\.(app|appex|framework)$/, "");
    if (/Tests(\.xctest)?$|TestSupport$/.test(name)) continue;
    units[name] = { covered: t.coveredLines, total: t.executableLines, excluded: 0 };
  }
  return units;
}

const pct = (u) => (u && u.total > 0 ? (100 * u.covered) / u.total : null);
const fmtPct = (p) => (p == null ? "—" : `${p.toFixed(1)}%`);

function totalOf(units) {
  const t = { covered: 0, total: 0, excluded: 0 };
  for (const u of Object.values(units)) add({ t }, "t", u);
  return t;
}

function delta(now, base) {
  if (!base) return "new";
  const a = pct(now);
  const b = pct(base);
  if (a == null || b == null) return "—";
  const d = a - b;
  if (Math.abs(d) < 0.05) return "±0.0";
  return `${d > 0 ? "+" : ""}${d.toFixed(1)}`;
}

/**
 * The job-summary Markdown for one coverage file, with the change vs main
 * when `baseline` (main's file for the same job) is given.
 */
export function renderSummary(cov, baseline = null) {
  const names = Object.keys(cov.units).sort();
  const out = [`### Coverage: ${cov.title}`, ""];
  out.push("Line coverage. Report only: coverage never fails CI (docs/TESTING.md, Coverage).");
  if (cov.partial) {
    out.push(
      "",
      "Partial run: only the units this change affects ran their tests, so each " +
        "number counts that unit's own tests only and can sit below main's full run.",
    );
  }
  if (cov.note) out.push("", cov.note);
  if (names.length === 0) {
    out.push("", "No unit ran its tests.");
    return `${out.join("\n")}\n`;
  }
  const withBase = baseline != null;
  out.push("");
  out.push(`| unit | lines | covered / total | excluded |${withBase ? " vs main |" : ""}`);
  out.push(`|---|---:|---:|---:|${withBase ? "---:|" : ""}`);
  for (const name of names) {
    const u = cov.units[name];
    const cells = [`\`${name}\``, fmtPct(pct(u)), `${u.covered} / ${u.total}`, `${u.excluded}`];
    if (withBase) cells.push(delta(u, baseline.units?.[name]));
    out.push(`| ${cells.join(" | ")} |`);
  }
  const t = totalOf(cov.units);
  const cells = [
    cov.partial ? "**total (units that ran)**" : "**total**",
    `**${fmtPct(pct(t))}**`,
    `${t.covered} / ${t.total}`,
    `${t.excluded}`,
  ];
  if (withBase) {
    // Compare like with like: only the units main reported too.
    const shared = names.filter((n) => baseline.units?.[n]);
    const pick = (units) => Object.fromEntries(shared.map((n) => [n, units[n]]));
    cells.push(
      shared.length ? delta(totalOf(pick(cov.units)), totalOf(pick(baseline.units))) : "—",
    );
  }
  out.push(`| ${cells.join(" | ")} |`);
  if (!withBase) out.push("", "No coverage from main to compare with yet.");
  return `${out.join("\n")}\n`;
}
