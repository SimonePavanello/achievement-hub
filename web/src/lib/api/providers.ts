/**
 * Provider catalog from `GET /api/v1/providers`.
 *
 * Pure module (no Next.js imports) so it can be unit-tested. Structure and status are validated
 * strictly; unknown capability or auth-method names from a newer API are ignored instead of
 * breaking the page.
 */

export type IntegrationStatus = "available" | "in_development" | "planned" | "unavailable";

export type AuthMethod = "openid2" | "oauth2" | "api_key" | "public_profile";

export type Capability =
  | "profile"
  | "library"
  | "playtime"
  | "achievement_schema"
  | "achievement_progress"
  | "unlock_timestamps"
  | "hidden_achievements"
  | "global_rarity"
  | "achievement_points"
  | "trophy_grades"
  | "hardcore_mode"
  | "completion_awards"
  | "recent_unlocks";

export interface ProviderMetric {
  /** `<provider>:<metric>`, e.g. `retroachievements:points`. Never summed across kinds. */
  kind: string;
  label: string;
}

/** How the provider is set up on this AchievementHub instance. Never contains secret values. */
export interface ProviderSetup {
  enabled: boolean;
  configured: boolean;
  /** Names of missing environment variables, for example `STEAM_WEB_API_KEY`. */
  missingSettings: string[];
  /** Accounts can be linked now: the integration exists and the instance is ready for it. */
  linkable: boolean;
}

export interface Provider {
  id: string;
  name: string;
  status: IntegrationStatus;
  summary: string;
  unavailableReason: string | null;
  authMethods: AuthMethod[];
  capabilities: Capability[];
  metrics: ProviderMetric[];
  documentationUrl: string | null;
  termsUrl: string | null;
  roadmap: string | null;
  /** `null` for unavailable providers, or when the API could not determine it. */
  setup: ProviderSetup | null;
}

export type ProvidersResult =
  | { state: "ok"; providers: Provider[] }
  | { state: "unavailable"; reason: string };

const STATUSES: readonly IntegrationStatus[] = [
  "available",
  "in_development",
  "planned",
  "unavailable",
];

const AUTH_METHODS: readonly AuthMethod[] = ["openid2", "oauth2", "api_key", "public_profile"];

const CAPABILITIES: readonly Capability[] = [
  "profile",
  "library",
  "playtime",
  "achievement_schema",
  "achievement_progress",
  "unlock_timestamps",
  "hidden_achievements",
  "global_rarity",
  "achievement_points",
  "trophy_grades",
  "hardcore_mode",
  "completion_awards",
  "recent_unlocks",
];

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isNullableString(value: unknown): value is string | null {
  return value === null || typeof value === "string";
}

function knownValues<T extends string>(value: unknown, allowed: readonly T[]): T[] | null {
  if (!Array.isArray(value)) return null;
  return value.filter((item): item is T => allowed.includes(item as T));
}

function parseMetric(value: unknown): ProviderMetric | null {
  if (!isRecord(value) || typeof value.kind !== "string" || typeof value.label !== "string") {
    return null;
  }
  return { kind: value.kind, label: value.label };
}

function parseSetup(value: unknown): ProviderSetup | null | undefined {
  if (value === null) return null;
  if (
    !isRecord(value) ||
    typeof value.enabled !== "boolean" ||
    typeof value.configured !== "boolean" ||
    !Array.isArray(value.missing_settings) ||
    !value.missing_settings.every((item) => typeof item === "string")
  ) {
    return undefined;
  }
  return {
    enabled: value.enabled,
    configured: value.configured,
    linkable: value.linkable === true,
    missingSettings: value.missing_settings as string[],
  };
}

function parseProvider(value: unknown): Provider | null {
  if (!isRecord(value)) return null;
  const {
    id,
    name,
    status,
    summary,
    unavailable_reason: unavailableReason,
    auth_methods: authMethods,
    capabilities,
    metrics,
    documentation_url: documentationUrl,
    terms_url: termsUrl,
    roadmap,
    setup,
  } = value;

  if (
    typeof id !== "string" ||
    typeof name !== "string" ||
    typeof summary !== "string" ||
    !STATUSES.includes(status as IntegrationStatus) ||
    !isNullableString(unavailableReason) ||
    !isNullableString(documentationUrl) ||
    !isNullableString(termsUrl) ||
    !isNullableString(roadmap) ||
    !Array.isArray(metrics)
  ) {
    return null;
  }

  const parsedAuthMethods = knownValues(authMethods, AUTH_METHODS);
  const parsedCapabilities = knownValues(capabilities, CAPABILITIES);
  const parsedMetrics = metrics.map(parseMetric);
  const parsedSetup = parseSetup(setup ?? null);
  if (
    !parsedAuthMethods ||
    !parsedCapabilities ||
    parsedMetrics.some((m) => m === null) ||
    parsedSetup === undefined
  ) {
    return null;
  }

  return {
    id,
    name,
    status: status as IntegrationStatus,
    summary,
    unavailableReason,
    authMethods: parsedAuthMethods,
    capabilities: parsedCapabilities,
    metrics: parsedMetrics as ProviderMetric[],
    documentationUrl,
    termsUrl,
    roadmap,
    setup: parsedSetup,
  };
}

/** Validates the JSON body of `/api/v1/providers`. Returns `null` for anything unexpected. */
export function parseProviders(payload: unknown): Provider[] | null {
  if (!isRecord(payload) || !Array.isArray(payload.providers)) return null;
  const providers = payload.providers.map(parseProvider);
  if (providers.some((provider) => provider === null)) return null;
  return providers as Provider[];
}

export interface FetchProvidersOptions {
  fetchImpl?: typeof fetch;
  timeoutMs?: number;
}

/** Loads the provider catalog. Never throws: failures become an `unavailable` result. */
export async function fetchProviders(
  baseUrl: string,
  { fetchImpl = fetch, timeoutMs = 2_000 }: FetchProvidersOptions = {},
): Promise<ProvidersResult> {
  let url: URL;
  try {
    url = new URL("/api/v1/providers", baseUrl);
  } catch {
    return { state: "unavailable", reason: "API_INTERNAL_URL is not a valid URL." };
  }

  let response: Response;
  try {
    response = await fetchImpl(url, {
      cache: "no-store",
      headers: { accept: "application/json" },
      signal: AbortSignal.timeout(timeoutMs),
    });
  } catch {
    return { state: "unavailable", reason: "The API is not reachable." };
  }

  if (!response.ok) {
    return { state: "unavailable", reason: `The API answered with HTTP ${response.status}.` };
  }

  const providers = parseProviders(await response.json().catch(() => null));
  if (!providers) {
    return { state: "unavailable", reason: "The API sent an unexpected response." };
  }
  return { state: "ok", providers };
}
