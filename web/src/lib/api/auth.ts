/**
 * AchievementHub accounts and sessions, as served by `/api/v1/auth/*` and `/api/v1/me`.
 *
 * Pure module (no Next.js imports) so it can be unit-tested. Only the server calls it: session
 * tokens never reach browser code.
 */

export type UserRole = "admin" | "member";

export interface User {
  id: string;
  email: string;
  displayName: string;
  role: UserRole;
  createdAt: string;
}

export interface AuthStatus {
  /** No account exists yet: the next registration creates the administrator. */
  setupRequired: boolean;
  registrationOpen: boolean;
}

export interface Session {
  token: string;
  /** When the session ends if it is not used. */
  expiresAt: Date;
  /** When the session ends at the latest. */
  absoluteExpiresAt: Date;
  user: User;
}

/** Messages per request field, for example `{ password: ["…"] }`. */
export type FieldErrors = Record<string, string[]>;

/** RFC 9457 problem details. */
export interface Problem {
  type: string;
  title: string;
  status: number;
  detail?: string;
  errors?: FieldErrors;
}

export type ApiResult<T> =
  | { ok: true; value: T }
  /** No valid session (401 without a problem specific to the request). */
  | { ok: false; kind: "unauthenticated" }
  | { ok: false; kind: "problem"; problem: Problem; retryAfterSeconds?: number }
  | { ok: false; kind: "unreachable"; reason: string };

/** Who the request is made for, forwarded to the API for rate limiting and the audit log. */
export interface ClientContext {
  ip?: string;
  userAgent?: string;
}

export interface RequestOptions {
  fetchImpl?: typeof fetch;
  timeoutMs?: number;
  client?: ClientContext;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function parseDate(value: unknown): Date | null {
  if (typeof value !== "string") return null;
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? null : date;
}

export function parseUser(value: unknown): User | null {
  if (!isRecord(value)) return null;
  const { id, email, display_name: displayName, role, created_at: createdAt } = value;
  if (
    typeof id !== "string" ||
    typeof email !== "string" ||
    typeof displayName !== "string" ||
    (role !== "admin" && role !== "member") ||
    typeof createdAt !== "string"
  ) {
    return null;
  }
  return { id, email, displayName, role, createdAt };
}

export function parseAuthStatus(value: unknown): AuthStatus | null {
  if (!isRecord(value)) return null;
  const { setup_required: setupRequired, registration_open: registrationOpen } = value;
  if (typeof setupRequired !== "boolean" || typeof registrationOpen !== "boolean") return null;
  return { setupRequired, registrationOpen };
}

export function parseSession(value: unknown): Session | null {
  if (!isRecord(value)) return null;
  const token = value.token;
  const expiresAt = parseDate(value.expires_at);
  const absoluteExpiresAt = parseDate(value.absolute_expires_at);
  const user = parseUser(value.user);
  if (typeof token !== "string" || token === "" || !expiresAt || !absoluteExpiresAt || !user) {
    return null;
  }
  return { token, expiresAt, absoluteExpiresAt, user };
}

function parseFieldErrors(value: unknown): FieldErrors | undefined {
  if (!isRecord(value)) return undefined;
  const errors: FieldErrors = {};
  for (const [field, messages] of Object.entries(value)) {
    if (Array.isArray(messages)) {
      errors[field] = messages.filter((message): message is string => typeof message === "string");
    }
  }
  return errors;
}

export function parseProblem(value: unknown): Problem | null {
  if (!isRecord(value)) return null;
  const { type, title, status, detail, errors } = value;
  if (typeof type !== "string" || typeof title !== "string" || typeof status !== "number") {
    return null;
  }
  return {
    type,
    title,
    status,
    ...(typeof detail === "string" ? { detail } : {}),
    ...(errors !== undefined ? { errors: parseFieldErrors(errors) } : {}),
  };
}

/** The slug of a problem type (`urn:achievementhub:problem:<slug>`), or the raw type. */
export function problemSlug(problem: Problem): string {
  const prefix = "urn:achievementhub:problem:";
  return problem.type.startsWith(prefix) ? problem.type.slice(prefix.length) : problem.type;
}

export interface ApiRequest<T> {
  method: "GET" | "POST" | "DELETE";
  path: string;
  body?: unknown;
  token?: string;
  /** Parses a 2xx body; `null` body for 204. */
  parse: (body: unknown) => T | null;
}

/** Calls the API and classifies the answer. Never throws. */
export async function request<T>(
  baseUrl: string,
  { method, path, body, token, parse }: ApiRequest<T>,
  { fetchImpl = fetch, timeoutMs = 5_000, client }: RequestOptions = {},
): Promise<ApiResult<T>> {
  let url: URL;
  try {
    url = new URL(path, baseUrl);
  } catch {
    return { ok: false, kind: "unreachable", reason: "API_INTERNAL_URL is not a valid URL." };
  }

  const headers: Record<string, string> = { accept: "application/json" };
  if (body !== undefined) headers["content-type"] = "application/json";
  if (token) headers.authorization = `Bearer ${token}`;
  if (client?.ip) headers["x-forwarded-for"] = client.ip;
  if (client?.userAgent) headers["user-agent"] = client.userAgent;

  let response: Response;
  try {
    response = await fetchImpl(url, {
      method,
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
      cache: "no-store",
      redirect: "error",
      signal: AbortSignal.timeout(timeoutMs),
    });
  } catch (error) {
    const timedOut = error instanceof DOMException && error.name === "TimeoutError";
    return {
      ok: false,
      kind: "unreachable",
      reason: timedOut ? "The API did not answer in time." : "The API is not reachable.",
    };
  }

  const payload: unknown =
    response.status === 204 ? null : await response.json().catch(() => undefined);

  if (response.ok) {
    const value = parse(payload);
    return value === null && response.status !== 204
      ? { ok: false, kind: "unreachable", reason: "The API sent an unexpected response." }
      : { ok: true, value: value as T };
  }

  const problem = parseProblem(payload);
  if (!problem) {
    return {
      ok: false,
      kind: "unreachable",
      reason: `The API answered with HTTP ${response.status}.`,
    };
  }
  if (response.status === 401 && problemSlug(problem) === "unauthenticated") {
    return { ok: false, kind: "unauthenticated" };
  }
  const retryAfter = Number.parseInt(response.headers.get("retry-after") ?? "", 10);
  return {
    ok: false,
    kind: "problem",
    problem,
    ...(Number.isFinite(retryAfter) && retryAfter > 0 ? { retryAfterSeconds: retryAfter } : {}),
  };
}

/** Whether the instance needs its first user or accepts registrations. */
export function fetchAuthStatus(
  baseUrl: string,
  options?: RequestOptions,
): Promise<ApiResult<AuthStatus>> {
  return request(baseUrl, { method: "GET", path: "/api/v1/auth/status", parse: parseAuthStatus }, options);
}

export interface SignInInput {
  email: string;
  password: string;
}

/** Signs in; the returned token must go straight into an HttpOnly cookie. */
export function signIn(
  baseUrl: string,
  { email, password }: SignInInput,
  options?: RequestOptions,
): Promise<ApiResult<Session>> {
  return request(
    baseUrl,
    { method: "POST", path: "/api/v1/auth/login", body: { email, password }, parse: parseSession },
    options,
  );
}

export interface SignUpInput {
  email: string;
  displayName: string;
  password: string;
}

/** Creates an account and signs it in. */
export function signUp(
  baseUrl: string,
  { email, displayName, password }: SignUpInput,
  options?: RequestOptions,
): Promise<ApiResult<Session>> {
  return request(
    baseUrl,
    {
      method: "POST",
      path: "/api/v1/auth/register",
      body: { email, display_name: displayName, password },
      parse: parseSession,
    },
    options,
  );
}

/** Ends the session on the server. */
export function signOut(
  baseUrl: string,
  token: string,
  options?: RequestOptions,
): Promise<ApiResult<null>> {
  return request(
    baseUrl,
    { method: "POST", path: "/api/v1/auth/logout", token, parse: () => null },
    options,
  );
}

/** The user of a session token. */
export function fetchCurrentUser(
  baseUrl: string,
  token: string,
  options?: RequestOptions,
): Promise<ApiResult<User>> {
  return request(baseUrl, { method: "GET", path: "/api/v1/me", token, parse: parseUser }, options);
}

/**
 * The client IP from an `X-Forwarded-For` header: its rightmost entry, the one added by the
 * closest proxy. Returns `undefined` when there is none.
 */
export function clientIpFromForwardedFor(header: string | null | undefined): string | undefined {
  if (!header) return undefined;
  const entries = header
    .split(",")
    .map((entry) => entry.trim())
    .filter(Boolean);
  return entries.at(-1);
}

/**
 * A safe place to go after signing in: a same-origin path, never another site and never an
 * authentication page. Anything else becomes `/`.
 */
export function safeNextPath(value: unknown): string {
  if (typeof value !== "string" || !value.startsWith("/")) return "/";
  // `//host` and `/\host` are protocol-relative URLs to other sites.
  if (value.startsWith("//") || value.startsWith("/\\")) return "/";
  if ([...value].some((char) => char.charCodeAt(0) < 0x20)) return "/";
  const path = value.split(/[?#]/, 1)[0];
  if (path === "/login" || path === "/register" || path.startsWith("/auth/")) return "/";
  return value;
}
