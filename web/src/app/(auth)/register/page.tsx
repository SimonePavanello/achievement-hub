import type { Metadata } from "next";
import Link from "next/link";
import { connection } from "next/server";
import { Suspense } from "react";

import { signUpAction } from "@/app/actions/auth";
import { AuthCard, AuthFormSkeleton, AuthNotice } from "@/app/(auth)/auth-card";
import { AuthSwitch, RegisterForm } from "@/components/auth-forms";
import { Button } from "@/components/ui/button";
import { fetchAuthStatus } from "@/lib/api/auth";
import { apiBaseUrl } from "@/lib/api/base-url";

export const metadata: Metadata = { title: "Create account" };

export default function RegisterPage() {
  return (
    <AuthCard
      eyebrow="New player"
      title="Create account"
      description="Your AchievementHub account. Gaming platform passwords are never asked for."
    >
      <Suspense fallback={<AuthFormSkeleton fields={4} />}>
        <RegisterPanel />
      </Suspense>
    </AuthCard>
  );
}

async function RegisterPanel() {
  await connection();
  const status = await fetchAuthStatus(apiBaseUrl());

  if (!status.ok) {
    return (
      <AuthNotice>The server cannot be reached right now. Try again in a moment.</AuthNotice>
    );
  }
  if (!status.value.registrationOpen) {
    return (
      <>
        <AuthNotice>
          Registration is closed on this instance. Ask its administrator for an account.
        </AuthNotice>
        <Button asChild variant="outline" className="w-full">
          <Link href="/login">Back to sign in</Link>
        </Button>
      </>
    );
  }

  const firstUser = status.value.setupRequired;
  return (
    <>
      {firstUser ? (
        <AuthNotice>
          You are the first player here: this account will administer the instance (provider
          settings and the security log).
        </AuthNotice>
      ) : null}
      <RegisterForm action={signUpAction} firstUser={firstUser} />
      {firstUser ? null : (
        <AuthSwitch prompt="Already registered?" href="/login" label="Sign in" />
      )}
    </>
  );
}
