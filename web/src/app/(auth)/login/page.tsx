import type { Metadata } from "next";
import Link from "next/link";
import { connection } from "next/server";
import { Suspense } from "react";

import { signInAction } from "@/app/actions/auth";
import { AuthCard, AuthFormSkeleton, AuthNotice } from "@/app/(auth)/auth-card";
import { AuthSwitch, LoginForm } from "@/components/auth-forms";
import { Button } from "@/components/ui/button";
import { fetchAuthStatus, safeNextPath } from "@/lib/api/auth";
import { apiBaseUrl } from "@/lib/api/base-url";

export const metadata: Metadata = { title: "Sign in" };

export default function LoginPage({ searchParams }: PageProps<"/login">) {
  return (
    <AuthCard eyebrow="Player login" title="Sign in" description="Continue tracking your legacy.">
      <Suspense fallback={<AuthFormSkeleton fields={2} />}>
        <LoginPanel searchParams={searchParams} />
      </Suspense>
    </AuthCard>
  );
}

async function LoginPanel({ searchParams }: Pick<PageProps<"/login">, "searchParams">) {
  await connection();
  const params = await searchParams;
  const next = safeNextPath(params.next);
  const status = await fetchAuthStatus(apiBaseUrl());

  if (status.ok && status.value.setupRequired) {
    return (
      <>
        <AuthNotice>This instance has no accounts yet. The first account administers it.</AuthNotice>
        <Button asChild className="w-full">
          <Link href="/register">Create the administrator account</Link>
        </Button>
      </>
    );
  }

  return (
    <>
      {params.expired === "1" ? (
        <AuthNotice>Your session has ended. Sign in again to continue.</AuthNotice>
      ) : null}
      {status.ok ? null : (
        <AuthNotice>The server cannot be reached right now. Try again in a moment.</AuthNotice>
      )}
      <LoginForm action={signInAction} next={next} />
      {status.ok && status.value.registrationOpen ? (
        <AuthSwitch prompt="New player?" href="/register" label="Create an account" />
      ) : null}
    </>
  );
}
