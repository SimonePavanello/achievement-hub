"use client";

import Link from "next/link";
import { useActionState, type ComponentProps } from "react";

import type { AuthFormState } from "@/app/actions/auth";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";

/** A Server Action used with `useActionState`. */
export type AuthAction = (state: AuthFormState, formData: FormData) => Promise<AuthFormState>;

const INITIAL_STATE: AuthFormState = {};

interface FormFieldProps extends Omit<ComponentProps<typeof Input>, "id" | "name"> {
  name: string;
  label: string;
  hint?: string;
  errors?: string[];
}

function FormField({ name, label, hint, errors, ...input }: FormFieldProps) {
  const id = `field-${name}`;
  const hintId = hint ? `${id}-hint` : undefined;
  const errorId = errors?.length ? `${id}-error` : undefined;
  const describedBy = [hintId, errorId].filter(Boolean).join(" ") || undefined;
  return (
    <div className="space-y-2">
      <Label htmlFor={id}>{label}</Label>
      <Input
        id={id}
        name={name}
        aria-invalid={errorId ? true : undefined}
        aria-describedby={describedBy}
        {...input}
      />
      {hint ? (
        <p id={hintId} className="text-xs text-muted-foreground">
          {hint}
        </p>
      ) : null}
      {errorId ? (
        <p id={errorId} className="text-sm text-destructive">
          {errors?.join(" ")}
        </p>
      ) : null}
    </div>
  );
}

function FormMessage({ message }: { message?: string }) {
  if (!message) return null;
  return (
    <p
      role="alert"
      className="rounded-md border border-destructive/50 bg-destructive/10 px-3 py-2 text-sm text-destructive"
    >
      {message}
    </p>
  );
}

/** Email and password sign-in. */
export function LoginForm({ action, next = "/" }: { action: AuthAction; next?: string }) {
  const [state, formAction, pending] = useActionState(action, INITIAL_STATE);
  return (
    <form action={formAction} className="space-y-5">
      <input type="hidden" name="next" value={next} />
      <FormMessage message={state.message} />
      <FormField
        name="email"
        label="Email"
        type="email"
        autoComplete="username"
        required
        maxLength={254}
        defaultValue={state.email}
        errors={state.fieldErrors?.email}
      />
      <FormField
        name="password"
        label="Password"
        type="password"
        autoComplete="current-password"
        required
        errors={state.fieldErrors?.password}
      />
      <Button type="submit" className="w-full" disabled={pending}>
        {pending ? "Signing in…" : "Sign in"}
      </Button>
    </form>
  );
}

/** Account creation. `firstUser` explains that the account will administer the instance. */
export function RegisterForm({ action, firstUser }: { action: AuthAction; firstUser: boolean }) {
  const [state, formAction, pending] = useActionState(action, INITIAL_STATE);
  return (
    <form action={formAction} className="space-y-5">
      <FormMessage message={state.message} />
      <FormField
        name="displayName"
        label="Display name"
        autoComplete="nickname"
        required
        maxLength={64}
        defaultValue={state.displayName}
        errors={state.fieldErrors?.displayName}
      />
      <FormField
        name="email"
        label="Email"
        type="email"
        autoComplete="email"
        required
        maxLength={254}
        defaultValue={state.email}
        errors={state.fieldErrors?.email}
      />
      <FormField
        name="password"
        label="Password"
        type="password"
        autoComplete="new-password"
        required
        minLength={12}
        maxLength={128}
        hint="12 to 128 characters. A passphrase of a few words is easy to remember."
        errors={state.fieldErrors?.password}
      />
      <FormField
        name="confirmPassword"
        label="Repeat password"
        type="password"
        autoComplete="new-password"
        required
        errors={state.fieldErrors?.confirmPassword}
      />
      <Button type="submit" className="w-full" disabled={pending}>
        {pending ? "Creating account…" : firstUser ? "Create administrator account" : "Create account"}
      </Button>
    </form>
  );
}

/** A line under a form pointing to the other authentication page. */
export function AuthSwitch({ prompt, href, label }: { prompt: string; href: string; label: string }) {
  return (
    <p className="text-center text-sm text-muted-foreground">
      {prompt}{" "}
      <Link href={href} className="font-medium text-neon-cyan underline-offset-4 hover:underline">
        {label}
      </Link>
    </p>
  );
}
