import { describe, expect, it } from "vitest";

import { isActive, NAV_ITEMS } from "@/lib/navigation";
import { CAPABILITY_LABELS, linkingText, providerColor } from "@/lib/providers";

describe("provider identity", () => {
  it("uses identity colours for known providers and a neutral fallback", () => {
    expect(providerColor("steam")).toBe("var(--provider-steam)");
    expect(providerColor("gog")).toBe("var(--provider-other)");
  });

  it("never mentions passwords as something users hand over", () => {
    for (const method of ["openid2", "oauth2", "api_key", "public_profile"] as const) {
      const text = linkingText("Example", method);
      expect(text).toContain("Example");
      expect(text).not.toMatch(/enter your password/i);
    }
    expect(linkingText("Steam", "openid2")).toBe(
      "Sign in through Steam. No password or key is shared with AchievementHub.",
    );
  });

  it("labels every capability", () => {
    for (const label of Object.values(CAPABILITY_LABELS)) {
      expect(label.length).toBeGreaterThan(0);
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
