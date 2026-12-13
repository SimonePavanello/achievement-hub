import { describe, expect, it, vi } from "vitest";

import {
  beginLink,
  completeLink,
  fetchLinkedAccounts,
  linkErrorMessage,
  linkWithForm,
  parseGamingAccount,
  requestSync,
  unlinkAccount,
} from "@/lib/api/accounts";

const BASE = "http://api:8080";

const ACCOUNT = {
  id: "0193b1c2-7d4e-7000-8000-000000000001",
  provider: "steam",
  external_id: "76561198000000042",
  display_name: "Pixel Pilgrim",
  avatar_url: "https://avatars.steamstatic.com/abc_full.jpg",
  profile_url: "https://steamcommunity.com/id/pixelpilgrim/",
  ownership: "verified",
  status: "active",
  linked_at: "2026-12-12T10:00:00Z",
  last_synced_at: null,
};

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

describe("parseGamingAccount", () => {
  it("reads an account and keeps only https links", () => {
    expect(parseGamingAccount(ACCOUNT)).toMatchObject({
      externalId: "76561198000000042",
      displayName: "Pixel Pilgrim",
      lastSyncedAt: null,
    });
    const unsafe = parseGamingAccount({ ...ACCOUNT, avatar_url: "javascript:alert(1)", profile_url: "http://x" });
    expect(unsafe?.avatarUrl).toBeNull();
    expect(unsafe?.profileUrl).toBeNull();
  });

  it.each([{ ...ACCOUNT, status: "gone" }, { ...ACCOUNT, display_name: 1 }, null])(
    "rejects malformed accounts %#",
    (payload) => {
      expect(parseGamingAccount(payload)).toBeNull();
    },
  );
});

describe("linking calls", () => {
  it("lists the accounts with the session token", async () => {
    const fetchImpl = vi.fn<typeof fetch>().mockResolvedValue(jsonResponse({ accounts: [ACCOUNT] }));
    const result = await fetchLinkedAccounts(BASE, "secret-token", { fetchImpl });
    expect(result.ok && result.value[0].provider).toBe("steam");
    expect(fetchImpl.mock.calls[0][1]?.headers).toMatchObject({ authorization: "Bearer secret-token" });
  });

  it("follows only https sign-in pages", async () => {
    const ok = vi
      .fn<typeof fetch>()
      .mockResolvedValue(jsonResponse({ redirect_url: "https://steamcommunity.com/openid/login?x=1" }));
    expect(await beginLink(BASE, "t", "steam", { fetchImpl: ok })).toEqual({
      ok: true,
      value: "https://steamcommunity.com/openid/login?x=1",
    });
    expect(String(ok.mock.calls[0][0])).toBe("http://api:8080/api/v1/me/accounts/link/steam");

    const unsafe = vi
      .fn<typeof fetch>()
      .mockResolvedValue(jsonResponse({ redirect_url: "http://evil.example/login" }));
    expect((await beginLink(BASE, "t", "steam", { fetchImpl: unsafe })).ok).toBe(false);
  });

  it("forwards the provider's query untouched", async () => {
    const fetchImpl = vi.fn<typeof fetch>().mockResolvedValue(jsonResponse(ACCOUNT, 201));
    const query = "state=abc&openid.mode=id_res&openid.sig=x%2By";
    const result = await completeLink(BASE, "t", "steam", query, { fetchImpl });
    expect(result.ok).toBe(true);
    expect(JSON.parse(String(fetchImpl.mock.calls[0][1]?.body))).toEqual({ query });
  });

  it("reports why a link failed", async () => {
    const fetchImpl = vi.fn<typeof fetch>().mockResolvedValue(
      jsonResponse(
        { type: "urn:achievementhub:problem:link-expired", title: "Link request expired", status: 400 },
        400,
      ),
    );
    const result = await completeLink(BASE, "t", "steam", "state=old", { fetchImpl });
    expect(result).toMatchObject({ ok: false, kind: "problem", problem: { status: 400 } });
    expect(linkErrorMessage("link-expired")).toMatch(/expired/);
    expect(linkErrorMessage("whatever")).toMatch(/could not be linked/);
  });

  it("links with a form, sending the values as they are", async () => {
    const fetchImpl = vi.fn<typeof fetch>().mockResolvedValue(
      jsonResponse({ ...ACCOUNT, provider: "retroachievements", ownership: "public_profile" }, 201),
    );
    const values = { username: "PixelPilgrim", api_key: "" };
    const result = await linkWithForm(BASE, "t", "retroachievements", values, { fetchImpl });
    expect(result).toMatchObject({ ok: true, value: { ownership: "public_profile" } });
    expect(String(fetchImpl.mock.calls[0][0])).toBe(
      "http://api:8080/api/v1/me/accounts/link/retroachievements/form",
    );
    expect(JSON.parse(String(fetchImpl.mock.calls[0][1]?.body))).toEqual({ values });
    expect(linkErrorMessage("link-account-not-found")).toMatch(/no account with this name/);
    expect(linkErrorMessage("link-credential-rejected")).toMatch(/rejected the key/);
  });

  it("unlinks with DELETE", async () => {
    const fetchImpl = vi.fn<typeof fetch>().mockResolvedValue(new Response(null, { status: 204 }));
    expect(await unlinkAccount(BASE, "t", ACCOUNT.id, { fetchImpl })).toEqual({ ok: true, value: null });
    expect(fetchImpl.mock.calls[0][1]?.method).toBe("DELETE");
  });
});

describe("synchronization", () => {
  it("reads the sync state of an account", () => {
    const account = parseGamingAccount({
      ...ACCOUNT,
      sync: {
        job: { status: "running", trigger: "manual", run_after: "2026-12-12T10:00:00Z", attempts: 1, last_error: null },
        last_run: {
          id: "x",
          trigger: "scheduled",
          mode: "full",
          status: "succeeded",
          started_at: "2026-12-12T09:00:00Z",
          finished_at: "2026-12-12T09:07:00Z",
          games_synced: 138,
          achievements_upserted: 4000,
          unlocks_recorded: 900,
          api_calls: 420,
          error_kind: null,
          error_message: null,
        },
      },
    });
    expect(account?.sync?.job?.status).toBe("running");
    expect(account?.sync?.lastRun).toMatchObject({ gamesSynced: 138, apiCalls: 420 });
    expect(parseGamingAccount(ACCOUNT)?.sync).toBeNull();
  });

  it("queues a sync with POST", async () => {
    const fetchImpl = vi.fn<typeof fetch>().mockResolvedValue(
      jsonResponse({ status: "queued", trigger: "manual", run_after: "2026-12-12T10:00:00Z", attempts: 0, last_error: null }, 202),
    );
    const result = await requestSync(BASE, "t", ACCOUNT.id, { fetchImpl });
    expect(result).toMatchObject({ ok: true, value: { status: "queued" } });
    expect(String(fetchImpl.mock.calls[0][0])).toBe(`http://api:8080/api/v1/me/accounts/${ACCOUNT.id}/sync`);
    expect(fetchImpl.mock.calls[0][1]?.method).toBe("POST");
  });
});
