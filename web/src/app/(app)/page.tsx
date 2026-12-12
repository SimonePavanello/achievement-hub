import { Suspense } from "react";

import { OverviewSummary } from "@/components/library-sections";
import { PageHeader } from "@/components/page-header";
import { ProvidersSkeleton } from "@/components/provider-views";
import { OverviewProviders } from "@/components/providers-section";
import { SystemStatusCard } from "@/components/system-status-card";
import { SystemStatusSkeleton } from "@/components/system-status-view";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Skeleton } from "@/components/ui/skeleton";

function TotalsSkeleton() {
  return (
    <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-4" aria-hidden>
      {Array.from({ length: 4 }, (_, index) => (
        <Skeleton key={index} className="h-28 rounded-xl" />
      ))}
    </div>
  );
}

export default function OverviewPage() {
  return (
    <div className="space-y-8">
      <PageHeader
        eyebrow="Player 1"
        title="Overview"
        description="Every achievement and trophy you earn, on every platform you play, in one place."
      />

      <Suspense fallback={<TotalsSkeleton />}>
        <OverviewSummary />
      </Suspense>

      <div className="grid gap-6 lg:grid-cols-5">
        <Card className="lg:col-span-3">
          <CardHeader>
            <CardTitle>Providers</CardTitle>
            <CardDescription>Integration status of each gaming platform.</CardDescription>
          </CardHeader>
          <CardContent>
            <Suspense fallback={<ProvidersSkeleton />}>
              <OverviewProviders />
            </Suspense>
          </CardContent>
        </Card>

        <Card className="lg:col-span-2">
          <CardHeader>
            <CardTitle>System status</CardTitle>
            <CardDescription>Live check of the AchievementHub API and its database.</CardDescription>
          </CardHeader>
          <CardContent>
            <Suspense fallback={<SystemStatusSkeleton />}>
              <SystemStatusCard />
            </Suspense>
          </CardContent>
        </Card>
      </div>
    </div>
  );
}
