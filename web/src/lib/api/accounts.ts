/**
 * The signed-in user's gaming accounts: `/api/v1/me/accounts` and the linking round trip.
 *
 * Pure module (no Next.js imports) so it can be unit-tested. Only the server calls it.
 */

import { request, type ApiResult, type RequestOptions } from "@/lib/api/auth";

export type AccountOwnership = "verified" | "public_profile";
export type AccountStatus = "active" | "needs_attention" | "disabled";

export interface SyncJob {
  status: "queued" | "running";
  trigger: "manual" | "scheduled";
  /** Not started before this time: retries wait with backoff. */
  runAfter: string;
  attempts: number;
  lastError: string | null;
}

export type SyncRunStatus = "running" | "succeeded" | "partial" | "failed" | "cancelled";

export interface SyncRun {
  status: SyncRunStatus;
  mode: "full" | "incremental";
  startedAt: string;
  finishedAt: string | null;
  gamesSynced: number;
  achievementsUpserted: number;
  unlocksRecorded: number;
  apiCalls: number;
  errorKind: string | null;
  errorMessage: string | null;
}

export interface AccountSync {
  job: SyncJob | null;
  lastRun: SyncRun | null;
}

export interface GamingAccount {
  id: string;
  /** Provider ID, for example `steam`. */
  provider: string;
  /** The account's ID on the provider, for example a SteamID64. */
  externalId: string;
  displayName: string | null;
  avatarUrl: string | null;
  profileUrl: string | null;
  ownership: AccountOwnership;
  status: AccountStatus;
  linkedAt: string;
  /** `null` until the first successful synchronization. */
  lastSyncedAt: string | null;
  /** Queued or running synchronization and the latest run; `null` when not reported. */
  sync: AccountSync | null;
}

/** Provider IDs as the API accepts them. */
export const PROVIDER_ID = /^[a-z][a-z0-9-]{0,31}$/;

/** Prefix of the form entries that hold the values of a provider's link form. */
export const LINK_VALUE_PREFIX = "value.";

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function nullableString(value: unknown): string | null | undefined {
  if (value === null) return null;
  return typeof value === "string" ? value : undefined;
}

/** Only https URLs are shown or followed. */
function httpsUrl(value: string | null): string | null {
  if (!value) return null;
  try {
    return new URL(value).protocol === "https:" ? value : null;
  } catch {
    return null;
  }
}

function count(value: unknown): number | null {
  return typeof value === "number" && Number.isInteger(value) && value >= 0 ? value : null;
}

export function parseSyncJob(value: unknown): SyncJob | null {
  if (!isRecord(value)) return null;
  const { status, trigger, run_after: runAfter } = value;
  const attempts = count(value.attempts);
  const lastError = nullableString(value.last_error);
  if (
    (status !== "queued" && status !== "running") ||
    (trigger !== "manual" && trigger !== "scheduled") ||
    typeof runAfter !== "string" ||
    attempts === null ||
    lastError === undefined
  ) {
    return null;
  }
  return { status, trigger, runAfter, attempts, lastError };
}

const RUN_STATUSES: readonly SyncRunStatus[] = ["running", "succeeded", "partial", "failed", "cancelled"];

export function parseSyncRun(value: unknown): SyncRun | null {
  if (!isRecord(value)) return null;
  const { status, mode, started_at: startedAt } = value;
  const finishedAt = nullableString(value.finished_at);
  const errorKind = nullableString(value.error_kind);
  const errorMessage = nullableString(value.error_message);
  const numbers = [
    count(value.games_synced),
    count(value.achievements_upserted),
    count(value.unlocks_recorded),
    count(value.api_calls),
  ];
  if (
    !RUN_STATUSES.includes(status as SyncRunStatus) ||
    (mode !== "full" && mode !== "incremental") ||
    typeof startedAt !== "string" ||
    finishedAt === undefined ||
    errorKind === undefined ||
    errorMessage === undefined ||
    numbers.some((number) => number === null)
  ) {
    return null;
  }
  const [gamesSynced, achievementsUpserted, unlocksRecorded, apiCalls] = numbers as number[];
  return {
    status: status as SyncRunStatus,
    mode,
    startedAt,
    finishedAt,
    gamesSynced,
    achievementsUpserted,
    unlocksRecorded,
    apiCalls,
    errorKind,
    errorMessage,
  };
}

function parseAccountSync(value: unknown): AccountSync | null {
  if (!isRecord(value)) return null;
  return {
    job: value.job === null ? null : parseSyncJob(value.job),
    lastRun: value.last_run === null ? null : parseSyncRun(value.last_run),
  };
}

export function parseGamingAccount(value: unknown): GamingAccount | null {
  if (!isRecord(value)) return null;
  const { id, provider, external_id: externalId, ownership, status, linked_at: linkedAt } = value;
  const displayName = nullableString(value.display_name);
  const avatarUrl = nullableString(value.avatar_url);
  const profileUrl = nullableString(value.profile_url);
  const lastSyncedAt = nullableString(value.last_synced_at);
  if (
    typeof id !== "string" ||
    typeof provider !== "string" ||
    typeof externalId !== "string" ||
    (ownership !== "verified" && ownership !== "public_profile") ||
    (status !== "active" && status !== "needs_attention" && status !== "disabled") ||
    typeof linkedAt !== "string" ||
    displayName === undefined ||
    avatarUrl === undefined ||
    profileUrl === undefined ||
    lastSyncedAt === undefined
  ) {
    return null;
  }
  return {
    id,
    provider,
    externalId,
    displayName,
    avatarUrl: httpsUrl(avatarUrl),
    profileUrl: httpsUrl(profileUrl),
    ownership,
    status,
    linkedAt,
    lastSyncedAt,
    sync: parseAccountSync(value.sync),
  };
}

function parseAccountList(value: unknown): GamingAccount[] | null {
  if (!isRecord(value) || !Array.isArray(value.accounts)) return null;
  const accounts = value.accounts.map(parseGamingAccount);
  return accounts.some((account) => account === null) ? null : (accounts as GamingAccount[]);
}

function parseRedirect(value: unknown): string | null {
  if (!isRecord(value) || typeof value.redirect_url !== "string") return null;
  return httpsUrl(value.redirect_url);
}

/** The signed-in user's gaming accounts. */
export function fetchLinkedAccounts(
  baseUrl: string,
  token: string,
  options?: RequestOptions,
): Promise<ApiResult<GamingAccount[]>> {
  return request(
    baseUrl,
    { method: "GET", path: "/api/v1/me/accounts", token, parse: parseAccountList },
    options,
  );
}

/** Starts linking: the provider's sign-in page (always https) for the browser. */
export function beginLink(
  baseUrl: string,
  token: string,
  provider: string,
  options?: RequestOptions,
): Promise<ApiResult<string>> {
  return request(
    baseUrl,
    {
      method: "POST",
      path: `/api/v1/me/accounts/link/${encodeURIComponent(provider)}`,
      token,
      parse: parseRedirect,
    },
    options,
  );
}

/** Finishes linking with the query string the provider sent back. */
export function completeLink(
  baseUrl: string,
  token: string,
  provider: string,
  query: string,
  options?: RequestOptions,
): Promise<ApiResult<GamingAccount>> {
  return request(
    baseUrl,
    {
      method: "POST",
      path: `/api/v1/me/accounts/link/${encodeURIComponent(provider)}/complete`,
      body: { query },
      token,
      parse: parseGamingAccount,
    },
    options,
  );
}

/** Links an account of a provider linked with a form, from the values of its inputs. */
export function linkWithForm(
  baseUrl: string,
  token: string,
  provider: string,
  values: Record<string, string>,
  options?: RequestOptions,
): Promise<ApiResult<GamingAccount>> {
  return request(
    baseUrl,
    {
      method: "POST",
      path: `/api/v1/me/accounts/link/${encodeURIComponent(provider)}/form`,
      body: { values },
      token,
      parse: parseGamingAccount,
    },
    options,
  );
}

/** Queues a synchronization of the account now (or joins its queued or running one). */
export function requestSync(
  baseUrl: string,
  token: string,
  id: string,
  options?: RequestOptions,
): Promise<ApiResult<SyncJob>> {
  return request(
    baseUrl,
    {
      method: "POST",
      path: `/api/v1/me/accounts/${encodeURIComponent(id)}/sync`,
      token,
      parse: parseSyncJob,
    },
    options,
  );
}

/** What to tell the user after a failed sync request, from the problem slug in the URL. */
export function syncErrorMessage(slug: string | undefined): string {
  switch (slug) {
    case "not-syncable":
      return "This account cannot be synchronized right now: check its status and the provider settings.";
    case "too-many-requests":
      return "Too many sync requests. Try again later.";
    default:
      return "The synchronization could not be queued. Try again.";
  }
}

/** Unlinks an account and deletes its synchronized data. */
export function unlinkAccount(
  baseUrl: string,
  token: string,
  id: string,
  options?: RequestOptions,
): Promise<ApiResult<null>> {
  return request(
    baseUrl,
    {
      method: "DELETE",
      path: `/api/v1/me/accounts/${encodeURIComponent(id)}`,
      token,
      parse: () => null,
    },
    options,
  );
}

/** What to tell the user after a failed link, from the problem slug in the URL. */
export function linkErrorMessage(slug: string | undefined): string {
  switch (slug) {
    case "provider-not-linkable":
      return "This provider cannot be linked on this instance yet.";
    case "link-expired":
      return "The link request expired or was already used. Start again.";
    case "link-rejected":
      return "The provider did not confirm the account. Start again.";
    case "link-account-not-found":
      return "The provider has no account with this name. Check the spelling and that the profile is public.";
    case "link-credential-rejected":
      return "The provider rejected the key. Check it, or leave it empty to use this instance's key.";
    case "validation-failed":
      return "Fill in the required fields and try again.";
    case "provider-unavailable":
      return "The provider cannot be reached right now. Try again later.";
    case "too-many-requests":
      return "Too many link attempts. Try again later.";
    default:
      return "The account could not be linked. Try again.";
  }
}
