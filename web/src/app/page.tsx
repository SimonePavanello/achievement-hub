import { CircleCheck, Gamepad2, Percent, Trophy } from "lucide-react";
import Link from "next/link";
import { Suspense } from "react";

import { PageHeader } from "@/components/page-header";
import { PixelCoin } from "@/components/pixel-art";
import { ProviderStatusBadge } from "@/components/provider-status-badge";
import { StatTile } from "@/components/stat-tile";
import { SystemStatusCard } from "@/components/system-status-card";
import { SystemStatusSkeleton } from "@/components/system-status-view";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { PROVIDERS } from "@/lib/providers";

const NO_ACCOUNTS = "Connect an account to start tracking.";

export default function OverviewPage() {
  return (
    <div className="space-y-8">
      <PageHeader
        eyebrow="Player 1"
        title="Overview"
        description="Every achievement and trophy you earn, on every platform you play, in one place."
      />

      <section
        aria-labelledby="insert-coin-title"
        className="arcade-marquee flex flex-col items-start gap-6 rounded-xl border p-6 sm:flex-row sm:items-center sm:p-8"
      >
        <PixelCoin className="size-16 shrink-0 sm:size-20" />
        <div className="flex-1 space-y-2">
          <h2 id="insert-coin-title" className="arcade-label text-base text-neon-yellow text-glow">
            Insert coin
          </h2>
          <p className="max-w-xl text-muted-foreground">
            No gaming accounts are connected yet. Link Steam or RetroAchievements once their
            integrations land, and your library, unlocks and progress will appear here.
          </p>
        </div>
        <Button asChild>
          <Link href="/accounts">See providers</Link>
        </Button>
      </section>

      <section aria-labelledby="totals-title" className="space-y-3">
        <h2 id="totals-title" className="text-lg font-semibold">
          Totals
        </h2>
        <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
          <StatTile label="Games" icon={Gamepad2} emptyHint={NO_ACCOUNTS} />
          <StatTile label="Achievements" icon={Trophy} emptyHint={NO_ACCOUNTS} />
          <StatTile label="Unlocked" icon={CircleCheck} emptyHint={NO_ACCOUNTS} />
          <StatTile label="Completion" icon={Percent} emptyHint={NO_ACCOUNTS} />
        </div>
        <p className="text-xs text-muted-foreground">
          Totals count achievements and completion only. Provider scores such as Gamerscore or
          RetroPoints are shown per provider and never added together.
        </p>
      </section>

      <div className="grid gap-6 lg:grid-cols-5">
        <Card className="lg:col-span-3">
          <CardHeader>
            <CardTitle>Providers</CardTitle>
            <CardDescription>Integration status of each gaming platform.</CardDescription>
          </CardHeader>
          <CardContent>
            <ul className="divide-y">
              {PROVIDERS.map((provider) => (
                <li key={provider.id} className="flex items-center justify-between gap-4 py-3">
                  <span className="flex items-center gap-3">
                    <span
                      aria-hidden
                      className="size-2.5 rounded-full"
                      style={{ backgroundColor: provider.color }}
                    />
                    <span className="text-sm font-medium">{provider.name}</span>
                  </span>
                  <ProviderStatusBadge status={provider.status} />
                </li>
              ))}
            </ul>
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
