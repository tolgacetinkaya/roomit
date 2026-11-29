import { Menu, Submenu } from "@tauri-apps/api/menu";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { updateCopy } from "./locales/en-updates.ts";

export async function installMacUpdateMenu(check: () => void): Promise<void> {
  const menu = await Menu.default();
  // macOS uses the first submenu as the application menu, with About at index 0.
  const [appMenu] = await menu.items();
  if (!(appMenu instanceof Submenu)) throw new Error("Roomit application menu unavailable");
  await appMenu.insert({
    text: updateCopy.nativeMenuLabel,
    action: async () => {
      const main = getCurrentWindow();
      try {
        if (await main.isMinimized()) await main.unminimize();
        await main.setFocus();
      } catch (error) {
        console.warn("Could not focus Roomit for the update check", error);
      }
      check();
    },
  }, 1);
  await menu.setAsAppMenu();
}
