import { describe, expect, it, vi } from "vitest";

import { fetchProviders, parseProviders } from "@/lib/api/providers";

const STEAM = {
  id: "steam",
  name: "Steam",
  status: "planned",
  summary: "Official Steam Web API.",
  unavailable_reason: null,
  auth_methods: ["openid2"],
  capabilities: ["profile", "achievement_schema", "global_rarity"],
  metrics: [],
  documentation_url: "https://partner.steamgames.com/doc/webapi_overview",
  terms_url: "https://steamcommunity.com/dev/apiterms",
  roadmap: "Milestone 3",
  setup: {
    enabled: true,
    configured: false,
    missing_settings: ["STEAM_WEB_API_KEY"],
    linkable: false,
    link_method: "redirect",
    link_form: [],
  },
};

const PSN = {
  id: "playstation",
  name: "PlayStation Network",
  status: "unavailable",
  summary: "Trophies earned on PlayStation consoles.",
  unavailable_reason: "Sony offers no public trophy API.",
  auth_methods: [],
  capabilities: [],
  metrics: [],
  documentation_url: null,
  terms_url: null,
  roadmap: "Re-evaluated in Milestone 7",
  setup: null,
};

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

describe("parseProviders", () => {
  it("maps the API payload to camelCase providers", () => {
    const [steam, psn] = parseProviders({ providers: [STEAM, PSN] }) ?? [];
    expect(steam).toEqual({
      id: "steam",
      name: "Steam",
      status: "planned",
      summary: "Official Steam Web API.",
      unavailableReason: null,
      authMethods: ["openid2"],
      capabilities: ["profile", "achievement_schema", "global_rarity"],
      metrics: [],
      documentationUrl: "https://partner.steamgames.com/doc/webapi_overview",
      termsUrl: "https://steamcommunity.com/dev/apiterms",
      roadmap: "Milestone 3",
      setup: {
        enabled: true,
        configured: false,
        missingSettings: ["STEAM_WEB_API_KEY"],
        linkable: false,
        linkMethod: "redirect",
        linkForm: [],
      },
    });
    expect(psn.setup).toBeNull();
    expect(psn.unavailableReason).toBe("Sony offers no public trophy API.");
  });

  it("keeps provider scores as separate metrics", () => {
    const [ra] =
      parseProviders({
        providers: [
          {
            ...STEAM,
            id: "retroachievements",
            metrics: [
              { kind: "retroachievements:points", label: "Points" },
              { kind: "retroachievements:retropoints", label: "RetroPoints" },
            ],
          },
        ],
      }) ?? [];
    expect(ra.metrics.map((metric) => metric.kind)).toEqual([
      "retroachievements:points",
      "retroachievements:retropoints",
    ]);
  });

  it("reads the link form of providers linked with a form", () => {
    const [ra] =
      parseProviders({
        providers: [
          {
            ...STEAM,
            id: "retroachievements",
            setup: {
              ...STEAM.setup,
              link_method: "form",
              link_form: [
                { name: "username", label: "Username", description: null, secret: false, required: true },
                { name: "api_key", label: "Key", description: "Optional.", secret: true, required: false },
              ],
            },
          },
        ],
      }) ?? [];
    expect(ra.setup?.linkMethod).toBe("form");
    expect(ra.setup?.linkForm).toEqual([
      { name: "username", label: "Username", description: null, secret: false, required: true },
      { name: "api_key", label: "Key", description: "Optional.", secret: true, required: false },
    ]);

    const malformed = parseProviders({
      providers: [
        { ...STEAM, setup: { ...STEAM.setup, link_form: [{ name: "Bad Name", label: "x" }] } },
      ],
    });
    expect(malformed).toBeNull();

    const [unknownMethod] =
      parseProviders({ providers: [{ ...STEAM, setup: { ...STEAM.setup, link_method: "magic" } }] }) ??
      [];
    expect(unknownMethod.setup?.linkMethod).toBeNull();
  });

  it("treats a missing setup as unknown", () => {
    const withoutSetup: Record<string, unknown> = { ...STEAM };
    delete withoutSetup.setup;
    const [steam] = parseProviders({ providers: [withoutSetup] }) ?? [];
    expect(steam.setup).toBeNull();
  });

  it("ignores capability names it does not know yet", () => {
    const [steam] =
      parseProviders({
        providers: [{ ...STEAM, capabilities: ["profile", "future_capability"] }],
      }) ?? [];
    expect(steam.capabilities).toEqual(["profile"]);
  });

  it.each([
    null,
    {},
    { providers: "steam" },
    { providers: [{ ...STEAM, status: "beta" }] },
    { providers: [{ ...STEAM, name: 42 }] },
    { providers: [{ ...STEAM, metrics: [{ kind: "steam:x" }] }] },
    { providers: [{ ...STEAM, capabilities: "profile" }] },
    { providers: [{ ...STEAM, setup: { enabled: true } }] },
    { providers: [{ ...STEAM, setup: { enabled: true, configured: true, missing_settings: [1] } }] },
  ])("rejects malformed payload %#", (payload) => {
    expect(parseProviders(payload)).toBeNull();
  });
});

describe("fetchProviders", () => {
  it("loads the catalog without caching", async () => {
    const fetchImpl = vi.fn().mockResolvedValue(jsonResponse({ providers: [STEAM, PSN] }));

    const result = await fetchProviders("http://api:8080", { fetchImpl });

    expect(result.state).toBe("ok");
    if (result.state === "ok") expect(result.providers).toHaveLength(2);
    const [url, init] = fetchImpl.mock.calls[0];
    expect(String(url)).toBe("http://api:8080/api/v1/providers");
    expect(init).toMatchObject({ cache: "no-store" });
  });

  it("reports the API as unavailable instead of inventing a catalog", async () => {
    const offline = vi.fn().mockRejectedValue(new TypeError("fetch failed"));
    expect(await fetchProviders("http://api:8080", { fetchImpl: offline })).toEqual({
      state: "unavailable",
      reason: "The API is not reachable.",
    });

    const failing = vi.fn().mockResolvedValue(jsonResponse({}, 500));
    expect(await fetchProviders("http://api:8080", { fetchImpl: failing })).toEqual({
      state: "unavailable",
      reason: "The API answered with HTTP 500.",
    });

    const garbage = vi.fn().mockResolvedValue(jsonResponse({ providers: [{}] }));
    expect(await fetchProviders("http://api:8080", { fetchImpl: garbage })).toEqual({
      state: "unavailable",
      reason: "The API sent an unexpected response.",
    });
  });
});
