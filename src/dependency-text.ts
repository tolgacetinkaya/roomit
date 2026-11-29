import { dependencyCopy as copy } from "./locales/en-dependencies.ts";

export interface DependencyFinding {
  name: string;
  version: string;
  direct: boolean;
  kind: "vulnerability" | "deprecated";
  reason: string;
  target: string | null;
  source: string;
}

export interface DependencyReport {
  projectName?: string | null;
  manager: string;
  checked: number;
  findings: DependencyFinding[];
  notes: string[];
  partial: boolean;
}

export function groupFindings(findings: DependencyFinding[]) {
  type PackageRow = {
    name: string;
    versions: Set<string>;
    advisories: Map<string, DependencyFinding[]>;
    deprecations: Map<string, DependencyFinding[]>;
  };
  const packages = new Map<string, PackageRow>();
  for (const finding of findings) {
    let row = packages.get(finding.name);
    if (!row) {
      row = {name: finding.name, versions: new Set(), advisories: new Map(), deprecations: new Map()};
      packages.set(finding.name, row);
    }
    row.versions.add(finding.version);
    const notices = finding.kind === "vulnerability" ? row.advisories : row.deprecations;
    const records = notices.get(finding.source);
    if (records) records.push(finding);
    else notices.set(finding.source, [finding]);
  }
  return [...packages.values()];
}

export function dependencyText(project: string, report: DependencyReport, prompt: boolean): string {
  const name = report.projectName || project;
  const lines = [
    prompt ? copy.promptIntro(name, report.manager) : copy.stepsIntro(name, report.manager),
    ...report.findings.map(finding => prompt ? copy.entry(finding) : `${copy.entry(finding)}\n  ${copy.nextStep(finding)}`),
  ];
  if (report.notes.length) lines.push(`${copy.caveats}: ${report.notes.join(" ")}`);
  if (!prompt) lines.push(copy.stepsEnd);
  return lines.join("\n");
}
