import type { InspectionReport } from "./report";
import type { ScanMode } from "./scan";

export const slots=["ai","folder","tool","device"] as const;
export type ScanSlot=typeof slots[number];

export function reportSlot(report: Pick<InspectionReport,"scope"|"aiToolId">): ScanSlot {
  if(report.scope==="ai")return report.aiToolId?"tool":"ai";
  return report.scope==="recursive"?"folder":"device";
}

export function selectionSlot(mode:ScanMode,toolId?:string):ScanSlot {
  if(mode==="ai")return toolId?"tool":"ai";
  return mode==="folder"?"folder":"device";
}

// Only the all-tools snapshot can represent this computer's AI storage.
export function workspaceSlot(view:string,selected:ScanSlot,hasAll:boolean):ScanSlot {
  if(view==="control")return hasAll?"ai":selected==="tool"?"tool":"ai";
  if(view==="tools")return selected==="tool"?"tool":"ai";
  return selected;
}
