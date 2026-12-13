"use server";

import { redirect } from "next/navigation";

import {
  beginLink,
  LINK_VALUE_PREFIX,
  linkWithForm,
  PROVIDER_ID,
  requestSync,
  unlinkAccount,
} from "@/lib/api/accounts";
import { problemSlug, type ApiResult } from "@/lib/api/auth";
import { apiBaseUrl } from "@/lib/api/base-url";
import { clientContext, sessionToken } from "@/lib/session";

const ACCOUNT_ID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

function field(formData: FormData, name: string): string {
  const value = formData.get(name);
  return typeof value === "string" ? value : "";
}

/** Where to go after a failed call: sign in again, or back to the page with the problem slug. */
function failure(result: Exclude<ApiResult<unknown>, { ok: true }>, param: string): never {
  if (result.kind === "unauthenticated") redirect("/auth/expired");
  const slug = result.kind === "problem" ? problemSlug(result.problem) : "unreachable";
  redirect(`/accounts?${param}=${encodeURIComponent(slug)}`);
}

async function requireToken(): Promise<string> {
  const token = await sessionToken();
  if (!token) redirect("/login?next=%2Faccounts");
  return token;
}

/** Starts linking: sends the browser to the provider's sign-in page. */
export async function startLinkAction(formData: FormData): Promise<void> {
  const provider = field(formData, "provider");
  if (!PROVIDER_ID.test(provider)) redirect("/accounts?link_error=not-found");
  const token = await requireToken();

  const result = await beginLink(apiBaseUrl(), token, provider, { client: await clientContext() });
  if (!result.ok) failure(result, "link_error");
  redirect(result.value);
}

const LINK_FIELD = /^[a-z][a-z0-9_]{0,31}$/;

/** The link form values in `formData`: `value.<input>` entries, by input name. */
function linkValues(formData: FormData): Record<string, string> {
  const values: Record<string, string> = {};
  for (const [key, value] of formData.entries()) {
    if (!key.startsWith(LINK_VALUE_PREFIX) || typeof value !== "string") continue;
    const name = key.slice(LINK_VALUE_PREFIX.length);
    if (LINK_FIELD.test(name)) values[name] = value;
  }
  return values;
}

/** Links an account of a provider linked with a form (a public username, an optional key). */
export async function linkWithFormAction(formData: FormData): Promise<void> {
  const provider = field(formData, "provider");
  if (!PROVIDER_ID.test(provider)) redirect("/accounts?link_error=not-found");
  const token = await requireToken();

  const result = await linkWithForm(apiBaseUrl(), token, provider, linkValues(formData), {
    client: await clientContext(),
  });
  if (!result.ok) failure(result, "link_error");
  redirect(`/accounts?linked=${encodeURIComponent(provider)}`);
}

/** Unlinks a gaming account and deletes its synchronized data. */
export async function unlinkAccountAction(formData: FormData): Promise<void> {
  const id = field(formData, "account");
  if (!ACCOUNT_ID.test(id)) redirect("/accounts?unlink_error=not-found");
  const token = await requireToken();

  const result = await unlinkAccount(apiBaseUrl(), token, id, { client: await clientContext() });
  if (!result.ok) failure(result, "unlink_error");
  redirect("/accounts?unlinked=1");
}

/** Queues a synchronization of a gaming account now. */
export async function syncAccountAction(formData: FormData): Promise<void> {
  const id = field(formData, "account");
  if (!ACCOUNT_ID.test(id)) redirect("/accounts?sync_error=not-found");
  const token = await requireToken();

  const result = await requestSync(apiBaseUrl(), token, id, { client: await clientContext() });
  if (!result.ok) failure(result, "sync_error");
  redirect("/accounts?sync=queued");
}
