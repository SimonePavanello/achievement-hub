import { NextResponse, type NextRequest } from "next/server";

import { AUTH_PAGES, SESSION_COOKIE } from "@/lib/session-cookie";

/**
 * Optimistic routing on the session cookie: signed-out visitors go to the sign-in page, signed-in
 * visitors skip it. Only the cookie's presence is checked; the API validates the session on
 * every request that needs it, and an invalid one ends at `/auth/expired`.
 */
export function proxy(request: NextRequest) {
  const { pathname, search } = request.nextUrl;
  if (pathname.startsWith("/auth/")) return NextResponse.next();

  const signedIn = request.cookies.has(SESSION_COOKIE);
  const authPage = AUTH_PAGES.includes(pathname);

  if (!signedIn && !authPage) {
    const login = new URL("/login", request.url);
    if (pathname !== "/") login.searchParams.set("next", `${pathname}${search}`);
    return NextResponse.redirect(login);
  }
  if (signedIn && authPage) {
    return NextResponse.redirect(new URL("/", request.url));
  }
  return NextResponse.next();
}

export const config = {
  // Everything except build assets and static files.
  matcher: ["/((?!_next/static|_next/image|favicon\\.ico|.*\\.(?:svg|png|jpg|jpeg|gif|webp|ico|txt)$).*)"],
};
