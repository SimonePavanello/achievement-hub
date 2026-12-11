import { describe, expect, it, vi } from "vitest";

import {
  clientIpFromForwardedFor,
  fetchAuthStatus,
  fetchCurrentUser,
  parseSession,
  parseUser,
  safeNextPath,
  signIn,
  signOut,
  signUp,
} from "@/lib/api/auth";

const BASE = "http://api:8080";

const USER = {
  id: "0193b1c2-7d4e-7000-8000-000000000001",
  email: "admin@example.org",
  display_name: "Player One",
  role: "admin",
  created_at: "2026-12-11T12:00:00Z",
};

const SESSION = {
  token: "secret-token",
  expires_at: "2026-12-18T12:00:00Z",
  absolute_expires_at: "2027-01-10T12:00:00Z",
  user: USER,
};

function jsonResponse(body: unknown, status = 200, headers: Record<string, string> = {}): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json", ...headers },
  });
}

function problem(slug: string, status: number, extra: Record<string, unknown> = {}) {
  return {
    type: `urn:achievementhub:problem:${slug}`,
    title: slug,
    status,
    ...extra,
  };
}

describe("parsers", () => {
  it("reads users and sessions", () => {
    expect(parseUser(USER)).toEqual({
      id: USER.id,
      email: USER.email,
      displayName: "Player One",
      role: "admin",
      createdAt: USER.created_at,
    });
    const session = parseSession(SESSION);
    expect(session?.token).toBe("secret-token");
    expect(session?.absoluteExpiresAt.toISOString()).toBe("2027-01-10T12:00:00.000Z");
  });

  it.each([
    null,
    { ...USER, role: "owner" },
    { ...USER, display_name: 3 },
  ])("rejects malformed users %#", (payload) => {
    expect(parseUser(payload)).toBeNull();
  });

  it.each([
    { ...SESSION, token: "" },
    { ...SESSION, expires_at: "soon" },
    { ...SESSION, user: null },
  ])("rejects malformed sessions %#", (payload) => {
    expect(parseSession(payload)).toBeNull();
  });
});

describe("signIn", () => {
  it("posts the credentials with the client context and returns the session", async () => {
    const fetchImpl = vi.fn<typeof fetch>().mockResolvedValue(jsonResponse(SESSION));
    const result = await signIn(
      BASE,
      { email: "admin@example.org", password: "correct horse battery" },
      { fetchImpl, client: { ip: "203.0.113.9", userAgent: "Firefox" } },
    );

    expect(result.ok && result.value.user.displayName).toBe("Player One");
    const [url, init] = fetchImpl.mock.calls[0];
    expect(String(url)).toBe("http://api:8080/api/v1/auth/login");
    expect(init?.method).toBe("POST");
    expect(JSON.parse(String(init?.body))).toEqual({
      email: "admin@example.org",
      password: "correct horse battery",
    });
    expect(init?.headers).toMatchObject({
      "content-type": "application/json",
      "x-forwarded-for": "203.0.113.9",
      "user-agent": "Firefox",
    });
    expect(init?.cache).toBe("no-store");
  });

  it("returns invalid credentials as a problem, not as a missing session", async () => {
    const fetchImpl = vi
      .fn<typeof fetch>()
      .mockResolvedValue(jsonResponse(problem("invalid-credentials", 401), 401));
    const result = await signIn(BASE, { email: "a@b.c", password: "x" }, { fetchImpl });
    expect(result).toMatchObject({ ok: false, kind: "problem", problem: { status: 401 } });
  });

  it("reads Retry-After when throttled", async () => {
    const fetchImpl = vi
      .fn<typeof fetch>()
      .mockResolvedValue(jsonResponse(problem("too-many-requests", 429), 429, { "retry-after": "42" }));
    const result = await signIn(BASE, { email: "a@b.c", password: "x" }, { fetchImpl });
    expect(result).toMatchObject({ ok: false, kind: "problem", retryAfterSeconds: 42 });
  });

  it("reports an unreachable API without throwing", async () => {
    const fetchImpl = vi.fn<typeof fetch>().mockRejectedValue(new TypeError("fetch failed"));
    const result = await signIn(BASE, { email: "a@b.c", password: "x" }, { fetchImpl });
    expect(result).toEqual({ ok: false, kind: "unreachable", reason: "The API is not reachable." });
  });
});

describe("signUp", () => {
  it("sends the display name in the API's field name and keeps field errors", async () => {
    const fetchImpl = vi.fn<typeof fetch>().mockResolvedValue(
      jsonResponse(
        problem("validation-failed", 422, { errors: { display_name: ["must contain 1 to 64 characters"] } }),
        422,
      ),
    );
    const result = await signUp(
      BASE,
      { email: "a@example.org", displayName: "", password: "correct horse battery" },
      { fetchImpl },
    );
    expect(JSON.parse(String(fetchImpl.mock.calls[0][1]?.body))).toMatchObject({ display_name: "" });
    expect(result).toMatchObject({
      ok: false,
      kind: "problem",
      problem: { errors: { display_name: ["must contain 1 to 64 characters"] } },
    });
  });
});

describe("sessions", () => {
  it("sends the token as a bearer credential", async () => {
    const fetchImpl = vi.fn<typeof fetch>().mockResolvedValue(jsonResponse(USER));
    const result = await fetchCurrentUser(BASE, "secret-token", { fetchImpl });
    expect(result.ok).toBe(true);
    expect(fetchImpl.mock.calls[0][1]?.headers).toMatchObject({ authorization: "Bearer secret-token" });
  });

  it("recognises a rejected session", async () => {
    const fetchImpl = vi
      .fn<typeof fetch>()
      .mockResolvedValue(jsonResponse(problem("unauthenticated", 401), 401));
    expect(await fetchCurrentUser(BASE, "old", { fetchImpl })).toEqual({
      ok: false,
      kind: "unauthenticated",
    });
  });

  it("accepts an empty 204 on sign-out", async () => {
    const fetchImpl = vi.fn<typeof fetch>().mockResolvedValue(new Response(null, { status: 204 }));
    expect(await signOut(BASE, "secret-token", { fetchImpl })).toEqual({ ok: true, value: null });
  });

  it("reads the registration status", async () => {
    const fetchImpl = vi
      .fn<typeof fetch>()
      .mockResolvedValue(jsonResponse({ setup_required: true, registration_open: true }));
    expect(await fetchAuthStatus(BASE, { fetchImpl })).toEqual({
      ok: true,
      value: { setupRequired: true, registrationOpen: true },
    });
  });
});

describe("clientIpFromForwardedFor", () => {
  it("takes the entry added by the closest proxy", () => {
    expect(clientIpFromForwardedFor("198.51.100.1, 203.0.113.9")).toBe("203.0.113.9");
    expect(clientIpFromForwardedFor("::1")).toBe("::1");
    expect(clientIpFromForwardedFor(null)).toBeUndefined();
    expect(clientIpFromForwardedFor(" , ")).toBeUndefined();
  });
});

describe("safeNextPath", () => {
  it.each([
    ["/games", "/games"],
    ["/games?sort=name#top", "/games?sort=name#top"],
    ["https://evil.example", "/"],
    ["//evil.example", "/"],
    ["/\\evil.example", "/"],
    ["/login", "/"],
    ["/register?x=1", "/"],
    ["/auth/expired", "/"],
    ["/games\nSet-Cookie: x", "/"],
    [undefined, "/"],
    [["/games"], "/"],
  ])("%j becomes %j", (input, expected) => {
    expect(safeNextPath(input)).toBe(expected);
  });
});
