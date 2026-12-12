import { redirect } from "next/navigation";
import type { NextRequest } from "next/server";

import { completeLink, PROVIDER_ID } from "@/lib/api/accounts";
import { problemSlug } from "@/lib/api/auth";
import { apiBaseUrl } from "@/lib/api/base-url";
import { clientContext, sessionToken } from "@/lib/session";

/**
 * Where the provider sends the browser back after signing in (Steam OpenID). The query string
 * goes to the API untouched; the API checks that it answers a link request this user started.
 *
 * Redirects are relative: behind Docker the request URL carries the server's bind address.
 */
export async function GET(
  request: NextRequest,
  { params }: { params: Promise<{ provider: string }> },
) {
  const { provider } = await params;
  if (!PROVIDER_ID.test(provider)) redirect("/accounts?link_error=not-found");

  const token = await sessionToken();
  if (!token) redirect("/login?next=%2Faccounts");

  const query = request.nextUrl.search.replace(/^\?/, "");
  const result = await completeLink(apiBaseUrl(), token, provider, query, {
    client: await clientContext(),
  });
  if (result.ok) redirect(`/accounts?linked=${encodeURIComponent(provider)}`);
  if (result.kind === "unauthenticated") redirect("/auth/expired");
  const slug = result.kind === "problem" ? problemSlug(result.problem) : "unreachable";
  redirect(`/accounts?link_error=${encodeURIComponent(slug)}`);
}
