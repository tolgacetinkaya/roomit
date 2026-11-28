export function storageOwners(tool: {id: string; dataPaths: string[]; sharesCodexStorage?: boolean}, hasOwnMeasurement: boolean): string[] {
  if (tool.id !== "chatgpt" || !tool.sharesCodexStorage) return [tool.id];
  return tool.dataPaths.length || hasOwnMeasurement ? [tool.id, "codex"] : ["codex"];
}
