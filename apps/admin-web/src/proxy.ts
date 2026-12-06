import { NextResponse, type NextRequest } from "next/server";

/**
 * Pages need a session cookie; without one, go to /login. The cookie's contents
 * are verified by every /api route and the Core API itself checks permissions.
 */
export function proxy(request: NextRequest) {
  const has = request.cookies.has("__Host-r9a_session") || request.cookies.has("r9a_session");
  if (!has) {
    const login = new URL("/login", request.url);
    const next = request.nextUrl.pathname + request.nextUrl.search;
    if (next !== "/") login.searchParams.set("next", next);
    return NextResponse.redirect(login);
  }
  return NextResponse.next();
}

export const config = {
  matcher: ["/((?!api/|login|_next/|favicon.ico|brand/|robots.txt).*)"],
};
