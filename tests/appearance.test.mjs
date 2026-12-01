import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { runInNewContext } from "node:vm";

const startup = readFileSync(new URL("../public/appearance.js", import.meta.url), "utf8");
const tokens = readFileSync(new URL("../src/tokens.css", import.meta.url), "utf8");

test("form field outlines stay visible on both themes", () => {
  function luminance(hex) {
    const rgb = hex.match(/../g).map(byte => parseInt(byte, 16) / 255)
      .map(value => value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4);
    return 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
  }
  for (const theme of tokens.split(':root[data-theme="light"]')) {
    const colors = new Map([...theme.matchAll(/--([\w-]+): #([\da-f]{6});/g)].map(([, name, hex]) => [name, luminance(hex)]));
    const border = colors.get("field-border");
    for (const surface of ["canvas", "panel", "rail"]) {
      const background = colors.get(surface);
      assert.ok((Math.max(border, background) + 0.05) / (Math.min(border, background) + 0.05) >= 3, surface);
    }
  }
});
test("the first paint uses the saved appearance or the current system preference", () => {
  for (const [saved, dark, preference, expected] of [
    ["light", true, "light", "light"],
    ["dark", false, "dark", "dark"],
    [null, false, "system", "light"],
    ["system", true, "system", "dark"],
    ["unknown", true, "system", "dark"],
    [new Error("storage unavailable"), false, "system", "light"],
  ]) {
    const dataset = {};
    runInNewContext(startup, {
      document: { documentElement: { dataset } },
      matchMedia: () => ({ matches: dark }),
      localStorage: { getItem() { if (saved instanceof Error) throw saved; return saved; } },
    });
    assert.deepEqual(dataset, { themePreference: preference, theme: expected });
  }
});
