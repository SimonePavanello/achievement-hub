import type { Metadata } from "next";

import { PageHeader } from "@/components/page-header";
import { ProviderStatusBadge } from "@/components/provider-status-badge";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { METRIC_LABELS, PROVIDERS } from "@/lib/providers";

export const metadata: Metadata = { title: "Connected Accounts" };

export default function AccountsPage() {
  return (
    <div className="space-y-8">
      <PageHeader
        eyebrow="Player select"
        title="Connected Accounts"
        description="Link the gaming accounts you want to track. AchievementHub never asks for your gaming passwords."
      />

      <ul className="grid gap-4 md:grid-cols-2">
        {PROVIDERS.map((provider) => {
          const connectable = provider.status === "available";
          return (
            <li key={provider.id}>
              <article
                aria-labelledby={`provider-${provider.id}`}
                className="arcade-panel flex h-full flex-col gap-4 border-t-4 p-5"
                style={{ borderTopColor: provider.color }}
              >
                <div className="flex items-start justify-between gap-3">
                  <h2 id={`provider-${provider.id}`} className="text-lg font-semibold">
                    {provider.name}
                  </h2>
                  <ProviderStatusBadge status={provider.status} />
                </div>

                <p className="text-sm text-muted-foreground">{provider.note}</p>

                <dl className="grid gap-2 text-sm">
                  <div>
                    <dt className="arcade-label text-muted-foreground">How to link</dt>
                    <dd className="mt-1">{provider.linking}</dd>
                  </div>
                  <div>
                    <dt className="arcade-label text-muted-foreground">Tracks</dt>
                    <dd className="mt-1 flex flex-wrap gap-1.5">
                      {provider.metrics.map((metric) => (
                        <Badge key={metric} variant="secondary" className="font-normal">
                          {METRIC_LABELS[metric]}
                        </Badge>
                      ))}
                    </dd>
                  </div>
                </dl>

                <div className="mt-auto flex items-center justify-between gap-3 pt-2">
                  <span className="text-xs text-muted-foreground">{provider.milestone}</span>
                  <Button disabled={!connectable} variant={connectable ? "default" : "outline"}>
                    {connectable ? "Connect" : "Not available yet"}
                  </Button>
                </div>
              </article>
            </li>
          );
        })}
      </ul>

      <p className="text-sm text-muted-foreground">
        Other platforms (GOG, Epic Games, Ubisoft Connect, EA app, Nintendo) have no public API for
        player achievements today. The provider integration guide in the repository documents why
        and what would change that.
      </p>
    </div>
  );
}
