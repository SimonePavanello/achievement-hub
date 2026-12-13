import { ArrowLeft } from "lucide-react";
import type { Metadata } from "next";
import Link from "next/link";
import { Suspense } from "react";

import { GameDetailSection } from "@/components/library-sections";
import type { AchievementFilter } from "@/components/library-views";
import { ProvidersSkeleton } from "@/components/provider-views";

export const metadata: Metadata = { title: "Game" };

export default function GamePage({ params, searchParams }: PageProps<"/games/[account]/[game]">) {
  return (
    <div className="space-y-6">
      <Link
        href="/games"
        className="inline-flex items-center gap-1 text-sm text-muted-foreground hover:text-foreground"
      >
        <ArrowLeft aria-hidden className="size-4" />
        My Games
      </Link>
      <Suspense fallback={<ProvidersSkeleton rows={6} />}>
        <Game params={params} searchParams={searchParams} />
      </Suspense>
    </div>
  );
}

async function Game({
  params,
  searchParams,
}: Pick<PageProps<"/games/[account]/[game]">, "params" | "searchParams">) {
  const [{ account, game }, { show, part }] = await Promise.all([params, searchParams]);
  const filter: AchievementFilter = show === "unlocked" || show === "locked" ? show : "all";
  // A game of a collection, by its key in the mapping.
  const selected = typeof part === "string" && /^[a-z0-9-]{1,100}$/.test(part) ? part : undefined;
  return <GameDetailSection accountId={account} gameId={game} filter={filter} part={selected} />;
}
