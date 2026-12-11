import "server-only";

import { cookies, headers } from "next/headers";
import { cache } from "react";

import { apiBaseUrl } from "@/lib/api/base-url";
import {
  clientIpFromForwardedFor,
  fetchCurrentUser,
  type ApiResult,
  type ClientContext,
  type Session,
  type User,
} from "@/lib/api/auth";
import { SESSION_COOKIE } from "@/lib/session-cookie";

/** Longest user agent forwarded to the API. */
const MAX_USER_AGENT = 256;

/**
 * `Secure` unless `AH_COOKIE_SECURE=false`, which is only for instances served over plain HTTP
 * on a trusted network (browsers accept secure cookies on http://localhost).
 */
function secureCookies(): boolean {
  return process.env.AH_COOKIE_SECURE !== "false";
}

/** The session token of the request, if any. */
export async function sessionToken(): Promise<string | undefined> {
  const value = (await cookies()).get(SESSION_COOKIE)?.value;
  return value ? value : undefined;
}

/** Stores a new session. Only in Server Actions and Route Handlers. */
export async function storeSession(session: Session): Promise<void> {
  (await cookies()).set(SESSION_COOKIE, session.token, {
    httpOnly: true,
    secure: secureCookies(),
    sameSite: "lax",
    path: "/",
    expires: session.absoluteExpiresAt,
  });
}

/** Forgets the session. Only in Server Actions and Route Handlers. */
export async function clearSession(): Promise<void> {
  (await cookies()).delete(SESSION_COOKIE);
}

/** The browser's address and user agent, forwarded to the API. */
export async function clientContext(): Promise<ClientContext> {
  const incoming = await headers();
  const userAgent = incoming.get("user-agent")?.slice(0, MAX_USER_AGENT);
  return {
    ip: clientIpFromForwardedFor(incoming.get("x-forwarded-for")),
    ...(userAgent ? { userAgent } : {}),
  };
}

export type CurrentUser =
  | { state: "signed-in"; user: User }
  | { state: "signed-out" }
  | { state: "unknown"; reason: string };

function toCurrentUser(result: ApiResult<User>): CurrentUser {
  if (result.ok) return { state: "signed-in", user: result.value };
  switch (result.kind) {
    case "unauthenticated":
      return { state: "signed-out" };
    case "problem":
      return { state: "unknown", reason: result.problem.detail ?? result.problem.title };
    case "unreachable":
      return { state: "unknown", reason: result.reason };
  }
}

/**
 * The signed-in user, asked to the API once per request. Reads cookies: call it inside a
 * `<Suspense>` boundary.
 */
export const currentUser = cache(async (): Promise<CurrentUser> => {
  const token = await sessionToken();
  if (!token) return { state: "signed-out" };
  return toCurrentUser(await fetchCurrentUser(apiBaseUrl(), token));
});
