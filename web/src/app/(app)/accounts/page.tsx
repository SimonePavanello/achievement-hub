import type { Metadata } from "next";
import { Suspense, type ReactNode } from "react";

import { LinkedAccountsSection } from "@/components/linked-accounts-section";
import { PageHeader } from "@/components/page-header";
import { ProvidersSkeleton } from "@/components/provider-views";
import { AccountsProviders } from "@/components/providers-section";
import { linkErrorMessage, PROVIDER_ID, syncErrorMessage } from "@/lib/api/accounts";
import { providerName } from "@/lib/providers";

export const metadata: Metadata = { title: "Connected Accounts" };

export default function AccountsPage({ searchParams }: PageProps<"/accounts">) {
  return (
    <div className="space-y-8">
      <PageHeader
        eyebrow="Player select"
        title="Connected Accounts"
        description="Link the gaming accounts you want to track. AchievementHub never asks for your gaming passwords."
      />

      <Suspense fallback={null}>
        <AccountsNotice searchParams={searchParams} />
      </Suspense>

      <section aria-labelledby="linked-title" className="space-y-4">
        <h2 id="linked-title" className="text-lg font-semibold">
          Your accounts
        </h2>
        <Suspense fallback={<ProvidersSkeleton rows={2} />}>
          <LinkedAccountsSection />
        </Suspense>
      </section>

      <Suspense fallback={<ProvidersSkeleton rows={6} />}>
        <AccountsProviders />
      </Suspense>
    </div>
  );
}

/** The outcome of the last link or unlink, from the URL the actions redirect to. */
async function AccountsNotice({ searchParams }: Pick<PageProps<"/accounts">, "searchParams">) {
  const params = await searchParams;
  const value = (name: string) => {
    const raw = params[name];
    return typeof raw === "string" ? raw : undefined;
  };

  const linked = value("linked");
  if (linked && PROVIDER_ID.test(linked)) {
    return <Notice tone="success">{providerName(linked)} account linked.</Notice>;
  }
  if (value("unlinked") === "1") {
    return <Notice tone="success">Account unlinked and its synchronized data deleted.</Notice>;
  }
  if (value("sync") === "queued") {
    return (
      <Notice tone="success">
        Synchronization queued. It runs in the background; this page updates by itself.
      </Notice>
    );
  }
  const syncError = value("sync_error");
  if (syncError) return <Notice tone="error">{syncErrorMessage(syncError)}</Notice>;
  const linkError = value("link_error");
  if (linkError) return <Notice tone="error">{linkErrorMessage(linkError)}</Notice>;
  if (value("unlink_error")) {
    return <Notice tone="error">The account could not be unlinked. Try again.</Notice>;
  }
  return null;
}

function Notice({ tone, children }: { tone: "success" | "error"; children: ReactNode }) {
  return (
    <p
      role={tone === "error" ? "alert" : "status"}
      className={
        tone === "error"
          ? "rounded-md border border-destructive/50 bg-destructive/10 px-4 py-3 text-sm text-destructive"
          : "rounded-md border border-neon-cyan/40 bg-neon-cyan/10 px-4 py-3 text-sm"
      }
    >
      {children}
    </p>
  );
}
