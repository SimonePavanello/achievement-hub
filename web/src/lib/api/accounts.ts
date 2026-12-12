/**
 * The signed-in user's gaming accounts: `/api/v1/me/accounts` and the linking round trip.
 *
 * Pure module (no Next.js imports) so it can be unit-tested. Only the server calls it.
 */

import { request, type ApiResult, type RequestOptions } from "@/lib/api/auth";

export type AccountOwnership = "verified" | "public_profile";
export type AccountStatus = "active" | "needs_attention" | "disabled";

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
}

/** Provider IDs as the API accepts them. */
export const PROVIDER_ID = /^[a-z][a-z0-9-]{0,31}$/;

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
    case "provider-unavailable":
      return "The provider cannot be reached right now. Try again later.";
    case "too-many-requests":
      return "Too many link attempts. Try again later.";
    default:
      return "The account could not be linked. Try again.";
  }
}
