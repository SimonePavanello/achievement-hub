/**
 * Name of the cookie holding the API session token. HttpOnly: browser scripts never see it.
 * `proxy.ts` only checks that it exists; the API decides whether it is valid.
 *
 * Kept in its own dependency-free module so the proxy can import it.
 */
export const SESSION_COOKIE = "ah_session";

/** Pages for signed-out visitors. Signed-in visitors are sent to the overview. */
export const AUTH_PAGES: readonly string[] = ["/login", "/register"];
