import { describe, expect, it, vi } from "vitest";

import { fetchSystemStatus, parseReadiness } from "@/lib/api/system-status";

const READY = {
  status: "up",
  version: "0.1.0",
  checks: [{ name: "database", status: "up", latency_ms: 3 }],
};

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

describe("parseReadiness", () => {
  it("accepts the API readiness payload", () => {
    expect(parseReadiness(READY)).toEqual({
      status: "up",
      version: "0.1.0",
      checks: [{ name: "database", status: "up", latencyMs: 3 }],
    });
  });

  it("keeps the sanitized error of a failing dependency", () => {
    const parsed = parseReadiness({
      ...READY,
      status: "down",
      checks: [{ name: "database", status: "down", latency_ms: 2001, error: "database unreachable" }],
    });
    expect(parsed?.checks[0]).toEqual({
      name: "database",
      status: "down",
      latencyMs: 2001,
      error: "database unreachable",
    });
  });

  it.each([
    null,
    "up",
    [],
    { status: "maybe", version: "1", checks: [] },
    { status: "up", version: 1, checks: [] },
    { status: "up", version: "1", checks: [{ name: "database", status: "up" }] },
  ])("rejects malformed payload %#", (payload) => {
    expect(parseReadiness(payload)).toBeNull();
  });
});

describe("fetchSystemStatus", () => {
  it("reports online when every dependency is up", async () => {
    const fetchImpl = vi.fn().mockResolvedValue(jsonResponse(READY));

    const status = await fetchSystemStatus("http://api:8080", { fetchImpl });

    expect(status).toEqual({
      state: "online",
      version: "0.1.0",
      checks: [{ name: "database", status: "up", latencyMs: 3 }],
    });
    const [url, init] = fetchImpl.mock.calls[0];
    expect(String(url)).toBe("http://api:8080/health/ready");
    expect(init).toMatchObject({ cache: "no-store" });
  });

  it("reports degraded when the API answers 503", async () => {
    const body = {
      ...READY,
      status: "down",
      checks: [{ name: "database", status: "down", latency_ms: 5, error: "database unreachable" }],
    };
    const fetchImpl = vi.fn().mockResolvedValue(jsonResponse(body, 503));

    const status = await fetchSystemStatus("http://api:8080", { fetchImpl });

    expect(status.state).toBe("degraded");
  });

  it("reports offline when the API cannot be reached", async () => {
    const fetchImpl = vi.fn().mockRejectedValue(new TypeError("fetch failed"));

    expect(await fetchSystemStatus("http://api:8080", { fetchImpl })).toEqual({
      state: "offline",
      reason: "The API is not reachable.",
    });
  });

  it("reports offline on unexpected statuses and bodies", async () => {
    const notFound = vi.fn().mockResolvedValue(jsonResponse({}, 404));
    expect(await fetchSystemStatus("http://api:8080", { fetchImpl: notFound })).toEqual({
      state: "offline",
      reason: "The API answered with HTTP 404.",
    });

    const garbage = vi.fn().mockResolvedValue(new Response("<html>", { status: 200 }));
    expect(await fetchSystemStatus("http://api:8080", { fetchImpl: garbage })).toEqual({
      state: "offline",
      reason: "The API sent an unexpected response.",
    });
  });

  it("rejects an invalid base URL without calling fetch", async () => {
    const fetchImpl = vi.fn();
    const status = await fetchSystemStatus("not a url", { fetchImpl });
    expect(status.state).toBe("offline");
    expect(fetchImpl).not.toHaveBeenCalled();
  });
});
