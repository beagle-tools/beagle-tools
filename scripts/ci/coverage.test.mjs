import assert from "node:assert/strict";
import { test } from "node:test";

import {
  excludedLines,
  fileTotals,
  packageFor,
  parseLcov,
  renderSummary,
  rustUnits,
  vitestUnit,
  xccovUnits,
} from "./coverage-lib.mjs";

const lcov = [
  "SF:/ws/crates/a/src/lib.rs",
  "DA:1,3",
  "DA:2,0",
  "DA:2,1",
  "DA:5,0",
  "end_of_record",
  "SF:/ws/crates/a/b/src/lib.rs",
  "DA:1,0",
  "end_of_record",
  "SF:/elsewhere/x.rs",
  "DA:1,1",
  "end_of_record",
].join("\n");

const packages = [
  { name: "a", dir: "/ws/crates/a" },
  { name: "b", dir: "/ws/crates/a/b" },
  { name: "idle", dir: "/ws/crates/idle" },
];

test("parseLcov keeps the highest hit count of a repeated line", () => {
  const files = parseLcov(lcov);
  assert.deepEqual(
    [...files.get("/ws/crates/a/src/lib.rs")],
    [
      [1, 3],
      [2, 1],
      [5, 0],
    ],
  );
  assert.equal(files.size, 3);
});

test("excludedLines honours LCOV_EXCL_LINE and START/STOP ranges", () => {
  const src = [
    "a",
    "b // LCOV_EXCL_LINE",
    "// LCOV_EXCL_START",
    "c",
    "// LCOV_EXCL_STOP",
    "d",
  ].join("\n");
  assert.deepEqual([...excludedLines(src)], [2, 3, 4, 5]);
  assert.deepEqual([...excludedLines("x\n// LCOV_EXCL_START\ny")], [2, 3]);
});

test("fileTotals drops excluded lines and counts them", () => {
  const hits = new Map([
    [1, 1],
    [2, 0],
    [3, 0],
  ]);
  assert.deepEqual(fileTotals(hits, new Set([3])), { covered: 1, total: 2, excluded: 1 });
});

test("packageFor picks the innermost package directory", () => {
  assert.equal(packageFor("/ws/crates/a/b/src/lib.rs", packages).name, "b");
  assert.equal(packageFor("/ws/crates/a/src/lib.rs", packages).name, "a");
  assert.equal(packageFor("/ws/crates/ab/src/lib.rs", packages), null);
});

test("rustUnits groups by package, applies markers, and keeps only the selection", () => {
  const read = (p) => (p.endsWith("a/src/lib.rs") ? "1\n2\n3\n4\n5 // LCOV_EXCL_LINE" : null);
  const all = rustUnits(lcov, packages, null, read);
  assert.deepEqual(all.a, { covered: 2, total: 2, excluded: 1 });
  assert.deepEqual(all.b, { covered: 0, total: 1, excluded: 0 });
  // A package with no instrumented code still shows, at 0 / 0.
  assert.deepEqual(all.idle, { covered: 0, total: 0, excluded: 0 });
  assert.deepEqual(Object.keys(rustUnits(lcov, packages, ["b"], read)), ["b"]);
});

test("vitestUnit reads the line totals of a json-summary report", () => {
  const summary = { total: { lines: { covered: 7, total: 10 }, statements: {} } };
  assert.deepEqual(vitestUnit(summary), { covered: 7, total: 10, excluded: 0 });
});

test("xccovUnits drops test bundles, test support and the bundle suffix", () => {
  const report = [
    { name: "Beagle.app", coveredLines: 9, executableLines: 10 },
    { name: "BeagleNotificationService.appex", coveredLines: 1, executableLines: 2 },
    { name: "BeagleTests.xctest", coveredLines: 5, executableLines: 5 },
    { name: "BeagleUITests.xctest", coveredLines: 5, executableLines: 5 },
    { name: "BeagleTestSupport", coveredLines: 5, executableLines: 5 },
    { name: "BeagleAPI", coveredLines: 1, executableLines: 2 },
    { name: "BeagleAPITests", coveredLines: 1, executableLines: 1 },
  ];
  assert.deepEqual(Object.keys(xccovUnits(report)), [
    "Beagle",
    "BeagleNotificationService",
    "BeagleAPI",
  ]);
  // An app's report: only the app and its extensions.
  assert.deepEqual(Object.keys(xccovUnits(report, true)), ["Beagle", "BeagleNotificationService"]);
});

const cov = {
  title: "rust (.)",
  partial: true,
  units: {
    b: { covered: 1, total: 4, excluded: 0 },
    a: { covered: 9, total: 10, excluded: 2 },
    c: { covered: 0, total: 0, excluded: 0 },
  },
};

test("renderSummary without a baseline lists units sorted, with a total", () => {
  const md = renderSummary(cov);
  assert.match(md, /^### Coverage: rust \(\.\)/);
  assert.match(md, /Partial run/);
  assert.match(
    md,
    /\| `a` \| 90\.0% \| 9 \/ 10 \| 2 \|\n\| `b` \| 25\.0% \| 1 \/ 4 \| 0 \|\n\| `c` \| — \| 0 \/ 0 \| 0 \|/,
  );
  assert.match(md, /\*\*total \(units that ran\)\*\* \| \*\*71\.4%\*\* \| 10 \/ 14 \| 2 \|/);
  assert.match(md, /No coverage from main to compare with yet/);
  assert.doesNotMatch(md, /vs main/);
});

test("renderSummary shows the change vs main per unit and in total", () => {
  const baseline = {
    units: {
      a: { covered: 8, total: 10, excluded: 0 },
      b: { covered: 1, total: 4, excluded: 0 },
      gone: { covered: 1, total: 1 },
    },
  };
  const md = renderSummary({ ...cov, partial: false }, baseline);
  assert.match(md, /\| unit \| lines \| covered \/ total \| excluded \| vs main \|/);
  assert.match(md, /\| `a` \| 90\.0% \| 9 \/ 10 \| 2 \| \+10\.0 \|/);
  assert.match(md, /\| `b` \| 25\.0% \| 1 \/ 4 \| 0 \| ±0\.0 \|/);
  assert.match(md, /\| `c` \| — \| 0 \/ 0 \| 0 \| new \|/);
  // The total compares only units main also has: 10/14 vs 9/14.
  assert.match(md, /\*\*total\*\* \| \*\*71\.4%\*\* \| 10 \/ 14 \| 2 \| \+7\.1 \|/);
  assert.doesNotMatch(md, /Partial run/);
});

test("renderSummary says so when no unit ran", () => {
  assert.match(renderSummary({ title: "t", partial: true, units: {} }), /No unit ran its tests/);
});
