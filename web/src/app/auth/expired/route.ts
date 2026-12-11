import { cookies } from "next/headers";
import { redirect } from "next/navigation";

import { fetchCurrentUser } from "@/lib/api/auth";
import { apiBaseUrl } from "@/lib/api/base-url";
import { SESSION_COOKIE } from "@/lib/session-cookie";

/**
 * Where pages send the browser when the API rejects its session. The cookie is cleared only
 * after the API confirms that the session is invalid, so a link from another site cannot sign
 * anyone out.
 *
 * Redirects are relative: behind Docker the request URL carries the server's bind address
 * (`0.0.0.0`), not the address the browser used.
 */
export async function GET() {
  const jar = await cookies();
  const token = jar.get(SESSION_COOKIE)?.value;
  if (token) {
    const result = await fetchCurrentUser(apiBaseUrl(), token);
    if (result.ok || result.kind !== "unauthenticated") {
      // Still valid, or the API cannot tell right now: keep the session.
      redirect("/");
    }
  }
  jar.delete(SESSION_COOKIE);
  redirect("/login?expired=1");
}
