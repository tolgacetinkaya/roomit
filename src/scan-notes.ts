import type { InspectionReport } from "./report";
import { coverageCopy as copy } from "./locales/en-coverage.ts";

type CoverageReport = Pick<InspectionReport, "status" | "totalSizeComplete" | "stats" | "warnings" | "warningsOmitted">;

export function scanState(report:CoverageReport & Partial<Pick<InspectionReport,"roots">>) {
  if(report.status!=="completed")return report.status;
  const {errors,skippedLinks,skippedSpecial,skippedMounts}=report.stats;
  const incomplete=report.roots?.some(root=>root.status!=="excluded" && (root.status!=="completed" || !root.sizeComplete));
  return !report.totalSizeComplete || incomplete || errors || skippedLinks || skippedSpecial || skippedMounts
    ? "partial" : "completed";
}

export function scanNotes(report: CoverageReport, query: string) {
  const status = scanState(report);
  const reasons = (Object.keys(copy.reasons) as (keyof typeof copy.reasons)[]).flatMap(key => {
    const count = report.stats[key] ?? 0;
    const [label, explanation] = copy.reasons[key];
    return count > 0 ? [{key, label, explanation, count}] : [];
  });
  const types=report.stats.readErrors;
  const categories=types ? (Object.keys(copy.errorTypes) as (keyof typeof copy.errorTypes)[])
    .filter(key=>key!=="unclassified").flatMap(key=>{
      const count=types[key];
      return count>0 ? [{label:copy.errorTypes[key] as string,count}] : [];
    }) : [];
  // Older snapshots have only an aggregate. Sampled warning strings cannot classify it.
  const remainder=report.stats.errors-categories.reduce((sum,category)=>sum+category.count,0);
  if(remainder>0)categories.push({label:copy.errorTypes.unclassified,count:remainder});
  const filter = query.trim().toLowerCase();
  return {
    summary: [copy[status], report.stats.errors === 0 ? copy.noReadErrors : ""].filter(Boolean).join(" "),
    reasons, categories,
    logCount: report.warnings.length + report.warningsOmitted,
    messages: report.warnings.filter(message => message.toLowerCase().includes(filter)),
  };
}
