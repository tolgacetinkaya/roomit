export const updateCopy = {
  available: (installed: string, next: string) => `Roomit ${next} is available. Installed version: ${installed}.`,
  current: (installed: string) => `Roomit ${installed} is up to date.`,
};
