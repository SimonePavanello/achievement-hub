import type { Metadata } from "next";
import { Suspense } from "react";

import { GamesSection } from "@/components/library-sections";
import { PageHeader } from "@/components/page-header";
import { ProvidersSkeleton } from "@/components/provider-views";
import { GAME_SORTS, type GameSort } from "@/lib/api/library";

export const metadata: Metadata = { title: "My Games" };

export default function GamesPage({ searchParams }: PageProps<"/games">) {
  return (
    <div className="space-y-8">
      <PageHeader
        eyebrow="Select your game"
        title="My Games"
        description="Your library across every linked account, with the progress of each game."
      />
      <Suspense fallback={<ProvidersSkeleton rows={6} />}>
        <Games searchParams={searchParams} />
      </Suspense>
    </div>
  );
}

async function Games({ searchParams }: Pick<PageProps<"/games">, "searchParams">) {
  const { sort } = await searchParams;
  const current = GAME_SORTS.find((value) => value === sort) ?? "recent";
  return <GamesSection sort={current as GameSort} />;
}
