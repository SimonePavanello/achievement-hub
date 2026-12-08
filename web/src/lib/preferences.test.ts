import { describe, expect, it } from "vitest";

import {
  DEFAULT_PREFERENCES,
  applyPreferences,
  parsePreferences,
  resolveTheme,
} from "@/lib/preferences";

describe("parsePreferences", () => {
  it("uses the defaults when nothing is stored", () => {
    expect(parsePreferences(null)).toEqual(DEFAULT_PREFERENCES);
    expect(parsePreferences("")).toEqual(DEFAULT_PREFERENCES);
  });

  it("ignores corrupt storage", () => {
    expect(parsePreferences("{not json")).toEqual(DEFAULT_PREFERENCES);
    expect(parsePreferences("[1,2]")).toEqual(DEFAULT_PREFERENCES);
  });

  it("keeps valid fields and replaces invalid ones", () => {
    expect(
      parsePreferences(JSON.stringify({ theme: "light", crt: "yes", reducedMotion: true })),
    ).toEqual({ theme: "light", crt: true, reducedMotion: true });
    expect(parsePreferences(JSON.stringify({ theme: "neon" })).theme).toBe("dark");
  });
});

describe("resolveTheme", () => {
  it("follows the OS only for the system preference", () => {
    expect(resolveTheme("system", true)).toBe("light");
    expect(resolveTheme("system", false)).toBe("dark");
    expect(resolveTheme("dark", true)).toBe("dark");
    expect(resolveTheme("light", false)).toBe("light");
  });
});

describe("applyPreferences", () => {
  it("writes the theme class and data attributes", () => {
    const root = document.createElement("html");

    applyPreferences(root, { theme: "light", crt: false, reducedMotion: true }, false);
    expect(root.classList.contains("dark")).toBe(false);
    expect(root.dataset).toMatchObject({ theme: "light", crt: "off", motion: "reduced" });

    applyPreferences(root, DEFAULT_PREFERENCES, true);
    expect(root.classList.contains("dark")).toBe(true);
    expect(root.dataset).toMatchObject({ theme: "dark", crt: "on", motion: "system" });
  });
});
