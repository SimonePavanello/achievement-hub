import type { Metadata } from "next";
import { Suspense } from "react";

import { PageHeader } from "@/components/page-header";
import { ProvidersSkeleton } from "@/components/provider-views";
import { AccountsProviders } from "@/components/providers-section";

export const metadata: Metadata = { title: "Connected Accounts" };

export default function AccountsPage() {
  return (
    <div className="space-y-8">
      <PageHeader
        eyebrow="Player select"
        title="Connected Accounts"
        description="Link the gaming accounts you want to track. AchievementHub never asks for your gaming passwords."
      />

      <Suspense fallback={<ProvidersSkeleton rows={6} />}>
        <AccountsProviders />
      </Suspense>
    </div>
  );
}
