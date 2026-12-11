"use server";

import { redirect } from "next/navigation";

import {
  problemSlug,
  safeNextPath,
  signIn,
  signOut,
  signUp,
  type ApiResult,
  type FieldErrors,
  type Session,
} from "@/lib/api/auth";
import { apiBaseUrl } from "@/lib/api/base-url";
import { clearSession, clientContext, sessionToken, storeSession } from "@/lib/session";

/** What a sign-in or registration form shows after a failed attempt. Never holds passwords. */
export interface AuthFormState {
  message?: string;
  fieldErrors?: FieldErrors;
  email?: string;
  displayName?: string;
}

/** API field names to form field names. */
const FORM_FIELDS: Record<string, string> = { display_name: "displayName" };

function field(formData: FormData, name: string): string {
  const value = formData.get(name);
  return typeof value === "string" ? value : "";
}

function failure(result: Exclude<ApiResult<Session>, { ok: true }>): AuthFormState {
  if (result.kind === "unreachable") {
    return { message: "The server cannot be reached right now. Try again in a moment." };
  }
  if (result.kind === "unauthenticated") {
    return { message: "Invalid email or password." };
  }
  const { problem } = result;
  switch (problemSlug(problem)) {
    case "validation-failed": {
      const fieldErrors: FieldErrors = {};
      for (const [name, messages] of Object.entries(problem.errors ?? {})) {
        fieldErrors[FORM_FIELDS[name] ?? name] = messages;
      }
      return { message: "Check the highlighted fields.", fieldErrors };
    }
    case "email-taken":
      return { fieldErrors: { email: ["An account with this email already exists."] } };
    case "too-many-requests":
      return {
        message: result.retryAfterSeconds
          ? `Too many attempts. Try again in ${result.retryAfterSeconds} seconds.`
          : "Too many attempts. Try again later.",
      };
    default:
      return { message: problem.detail ?? problem.title };
  }
}

/** Signs in with email and password, then continues to the page the user wanted. */
export async function signInAction(
  _previous: AuthFormState,
  formData: FormData,
): Promise<AuthFormState> {
  const email = field(formData, "email").trim();
  const password = field(formData, "password");
  if (!email || !password) {
    return { email, message: "Enter your email and password." };
  }

  const result = await signIn(apiBaseUrl(), { email, password }, { client: await clientContext() });
  if (!result.ok) return { ...failure(result), email };

  await storeSession(result.value);
  redirect(safeNextPath(field(formData, "next")));
}

/** Creates an account (the first one is the administrator) and signs it in. */
export async function signUpAction(
  _previous: AuthFormState,
  formData: FormData,
): Promise<AuthFormState> {
  const displayName = field(formData, "displayName").trim();
  const email = field(formData, "email").trim();
  const password = field(formData, "password");
  const confirm = field(formData, "confirmPassword");
  if (password !== confirm) {
    return {
      displayName,
      email,
      fieldErrors: { confirmPassword: ["The passwords do not match."] },
    };
  }

  const result = await signUp(
    apiBaseUrl(),
    { email, displayName, password },
    { client: await clientContext() },
  );
  if (!result.ok) return { ...failure(result), displayName, email };

  await storeSession(result.value);
  redirect("/");
}

/** Ends the session on the server and forgets the cookie. */
export async function signOutAction(): Promise<void> {
  const token = await sessionToken();
  if (token) {
    // The cookie is cleared even if the API cannot be reached: the session then expires alone.
    await signOut(apiBaseUrl(), token, { client: await clientContext() });
  }
  await clearSession();
  redirect("/login");
}
