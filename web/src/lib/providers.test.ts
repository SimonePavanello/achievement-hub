import { describe, expect, it } from "vitest";

import { isActive, NAV_ITEMS } from "@/lib/navigation";
import { PROVIDERS } from "@/lib/providers";

describe("provider catalog", () => {
  it("has unique provider ids", () => {
    const ids = PROVIDERS.map((provider) => provider.id);
    expect(new Set(ids).size).toBe(ids.length);
  });

  it("does not claim any integration is available before an adapter ships", () => {
    // Update together with docs/PROVIDER_INTEGRATION.md when an adapter is verified.
    expect(PROVIDERS.filter((provider) => provider.status === "available")).toEqual([]);
  });

  it("explains every unavailable provider", () => {
    for (const provider of PROVIDERS.filter((p) => p.status === "unavailable")) {
      expect(provider.note.length).toBeGreaterThan(20);
    }
  });
});

describe("navigation", () => {
  it("lists every main section", () => {
    expect(NAV_ITEMS.map((item) => item.label)).toEqual([
      "Overview",
      "My Games",
      "Achievements",
      "Collections",
      "Statistics",
      "Connected Accounts",
      "Settings",
    ]);
  });

  it("marks the active section, including nested routes", () => {
    expect(isActive("/", "/")).toBe(true);
    expect(isActive("/", "/games")).toBe(false);
    expect(isActive("/games", "/games/123")).toBe(true);
    expect(isActive("/games", "/gamesx")).toBe(false);
  });
});
