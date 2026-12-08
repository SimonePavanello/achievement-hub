/**
 * Readiness of the AchievementHub API, as reported by `GET /health/ready`.
 *
 * Pure module (no Next.js imports) so it can be unit-tested; the server component that calls it
 * supplies the base URL from `API_INTERNAL_URL` at request time.
 */

export type HealthStatus = "up" | "down";

export interface DependencyCheck {
  name: string;
  status: HealthStatus;
  latencyMs: number;
  error?: string;
}

export interface Readiness {
  status: HealthStatus;
  version: string;
  checks: DependencyCheck[];
}

export type SystemStatus =
  | { state: "online"; version: string; checks: DependencyCheck[] }
  | { state: "degraded"; version: string; checks: DependencyCheck[] }
  | { state: "offline"; reason: string };

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isHealthStatus(value: unknown): value is HealthStatus {
  return value === "up" || value === "down";
}

function parseCheck(value: unknown): DependencyCheck | null {
  if (!isRecord(value)) return null;
  const { name, status, latency_ms: latencyMs, error } = value;
  if (typeof name !== "string" || !isHealthStatus(status) || typeof latencyMs !== "number") {
    return null;
  }
  return {
    name,
    status,
    latencyMs,
    ...(typeof error === "string" ? { error } : {}),
  };
}

/** Validates the JSON body of `/health/ready`. Returns `null` for anything unexpected. */
export function parseReadiness(payload: unknown): Readiness | null {
  if (!isRecord(payload)) return null;
  const { status, version, checks } = payload;
  if (!isHealthStatus(status) || typeof version !== "string" || !Array.isArray(checks)) {
    return null;
  }
  const parsed = checks.map(parseCheck);
  if (parsed.some((check) => check === null)) return null;
  return { status, version, checks: parsed as DependencyCheck[] };
}

export interface FetchSystemStatusOptions {
  fetchImpl?: typeof fetch;
  timeoutMs?: number;
}

/** Asks the API for its readiness. Never throws: failures become an `offline` status. */
export async function fetchSystemStatus(
  baseUrl: string,
  { fetchImpl = fetch, timeoutMs = 2_000 }: FetchSystemStatusOptions = {},
): Promise<SystemStatus> {
  let url: URL;
  try {
    url = new URL("/health/ready", baseUrl);
  } catch {
    return { state: "offline", reason: "API_INTERNAL_URL is not a valid URL." };
  }

  let response: Response;
  try {
    response = await fetchImpl(url, {
      cache: "no-store",
      headers: { accept: "application/json" },
      signal: AbortSignal.timeout(timeoutMs),
    });
  } catch (error) {
    const timedOut = error instanceof DOMException && error.name === "TimeoutError";
    return {
      state: "offline",
      reason: timedOut ? "The API did not answer in time." : "The API is not reachable.",
    };
  }

  if (response.status !== 200 && response.status !== 503) {
    return { state: "offline", reason: `The API answered with HTTP ${response.status}.` };
  }

  const readiness = parseReadiness(await response.json().catch(() => null));
  if (!readiness) {
    return { state: "offline", reason: "The API sent an unexpected response." };
  }

  return {
    state: readiness.status === "up" && response.ok ? "online" : "degraded",
    version: readiness.version,
    checks: readiness.checks,
  };
}
