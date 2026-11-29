import test from "node:test";
import assert from "node:assert/strict";
import { dependencyText, groupFindings } from "../src/dependency-text.ts";

const report = {
  manager: "pnpm", checked: 3, notes: ["One private source skipped."],
  findings: [
    {name: "demo", version: "1.0.0", direct: true, kind: "vulnerability", reason: "Unsafe path handling", target: "1.0.2", source: "https://osv.dev/vulnerability/TEST"},
    {name: "old-demo", version: "2.0.0", direct: false, kind: "deprecated", reason: "Use new-demo instead", target: null, source: "https://www.npmjs.com/package/old-demo"},
  ],
};

test("one package row counts distinct advisories and preserves findings for each locked version", () => {
  const [advisory, deprecated] = report.findings;
  const anotherVersion = {...advisory, version: "0.9.0", target: "0.9.3", direct: false};
  const secondAdvisory = {...advisory, source: advisory.source + "-2", target: null};
  const samePackageDeprecated = {...deprecated, name: advisory.name, version: advisory.version};
  const rows = groupFindings([advisory, anotherVersion, secondAdvisory, samePackageDeprecated, deprecated]);
  assert.deepEqual(rows.map(r => r.name), ["demo", "old-demo"]);
  assert.deepEqual([...rows[0].versions], ["1.0.0", "0.9.0"]);
  assert.equal(rows[0].advisories.size, 2);
  assert.deepEqual(rows[0].advisories.get(advisory.source), [advisory, anotherVersion]);
  assert.equal(rows[0].deprecations.size, 1);
});

test("update steps identify the project, dependency relationship, evidence and coverage", () => {
  const steps = dependencyText("sample", report, false);
  for (const text of ['"sample"', "pnpm", "demo@1.0.0 (direct", "1.0.2", "old-demo@2.0.0 (transitive",
    "Use new-demo instead", report.findings[0].source, report.notes[0], "reported fix 1.0.2", "its direct parent"]) {
    assert.ok(steps.includes(text), text);
  }
});

test("prompt quotes advisory text and proposes review before editing", () => {
  const prompt = dependencyText("demo-project", report, true);
  assert.ok(prompt.includes('"demo-project"'));
  assert.ok(prompt.includes("Ask before modifying files."));
  assert.ok(prompt.includes('"Unsafe path handling"'));
  assert.equal(prompt.includes("Reported fix: null"), false);
  assert.ok(dependencyText("checkout", {...report, projectName: "actual-project"}, true).includes('"actual-project"'));
});
