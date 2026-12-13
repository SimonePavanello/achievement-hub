import "server-only";

import { CircleCheck, Gamepad2, Percent, Trophy } from "lucide-react";
import Link from "next/link";
import { notFound, redirect } from "next/navigation";
import { connection } from "next/server";

import {
  AchievementList,
  CompletionBar,
  gameHref,
  GameList,
  ProviderImage,
  RecentUnlockList,
  SortLinks,
  type AchievementFilter,
} from "@/components/library-views";
import { PixelCoin } from "@/components/pixel-art";
import { StatTile } from "@/components/stat-tile";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import type { ApiResult } from "@/lib/api/auth";
import { apiBaseUrl } from "@/lib/api/base-url";
import {
  fetchGame,
  fetchGames,
  fetchSummary,
  formatCount,
  formatPlaytime,
  lastPlayed,
  valueOf,
  type GameSort,
} from "@/lib/api/library";
import { providerName } from "@/lib/providers";
import { sessionToken } from "@/lib/session";
import { exactTime, relativeTime } from "@/lib/time";

/*
 * Server components that read the signed-in user's synchronized data at request time. Render
 * them inside <Suspense>: with Cache Components, request data must stream behind a boundary.
 */

async function token(): Promise<string> {
  await connection();
  const value = await sessionToken();
  if (!value) redirect("/auth/expired");
  return value;
}

/** The reason a call failed, or a redirect when the session is gone. */
function failure(result: Exclude<ApiResult<unknown>, { ok: true }>): string {
  if (result.kind === "unauthenticated") redirect("/auth/expired");
  if (result.kind === "problem") return result.problem.detail ?? result.problem.title;
  return result.reason;
}

function Unavailable({ what, reason }: { what: string; reason: string }) {
  return (
    <p role="status" className="rounded-lg border border-dashed p-4 text-sm text-muted-foreground">
      {what} could not be loaded. {reason}
    </p>
  );
}

const NO_ACCOUNTS = "Connect an account to start tracking.";
const NOT_SYNCED = "Waiting for the first synchronization.";

/** Overview: the welcome for new players, the totals and the latest unlocks. */
export async function OverviewSummary() {
  const result = await fetchSummary(apiBaseUrl(), await token());
  if (!result.ok) return <Unavailable what="Your totals" reason={failure(result)} />;
  const summary = result.value;
  const hint = summary.accounts === 0 ? NO_ACCOUNTS : NOT_SYNCED;
  const hasAchievements = summary.achievementsTotal > 0;

  return (
    <div className="space-y-8">
      {summary.accounts === 0 ? (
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
              No gaming account is linked yet. Link your Steam account and your library, unlocks
              and progress will appear here after the first synchronization.
            </p>
          </div>
          <Button asChild>
            <Link href="/accounts">Link an account</Link>
          </Button>
        </section>
      ) : null}

      <section aria-labelledby="totals-title" className="space-y-3">
        <h2 id="totals-title" className="text-lg font-semibold">
          Totals
        </h2>
        <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
          <StatTile
            label="Games"
            icon={Gamepad2}
            value={summary.games > 0 ? formatCount(summary.games) : undefined}
            emptyHint={hint}
          />
          <StatTile
            label="Achievements"
            icon={Trophy}
            value={hasAchievements ? formatCount(summary.achievementsTotal) : undefined}
            emptyHint={summary.games > 0 ? "None of your games has achievements." : hint}
          />
          <StatTile
            label="Unlocked"
            icon={CircleCheck}
            value={hasAchievements ? formatCount(summary.achievementsUnlocked) : undefined}
            emptyHint={summary.games > 0 ? "None of your games has achievements." : hint}
          />
          <StatTile
            label="Completion"
            icon={Percent}
            value={summary.completionPercent === null ? undefined : `${summary.completionPercent}%`}
            emptyHint={summary.games > 0 ? "None of your games has achievements." : hint}
          />
        </div>
        <p className="text-xs text-muted-foreground">
          {summary.games > 0
            ? `${formatCount(summary.perfectGames)} perfect ${summary.perfectGames === 1 ? "game" : "games"} · ${formatCount(summary.gamesWithAchievements)} with achievements${summary.playtimeMinutes > 0 ? ` · ${formatPlaytime(summary.playtimeMinutes)} played` : ""}. `
            : ""}
          Totals count achievements and completion only. Provider scores such as Gamerscore or
          RetroPoints are shown per provider and never added together.
        </p>
      </section>

      {summary.games > 0 ? (
        <Card>
          <CardHeader>
            <CardTitle>Latest unlocks</CardTitle>
            <CardDescription>Across every linked account, newest first.</CardDescription>
          </CardHeader>
          <CardContent>
            <RecentUnlockList unlocks={summary.recentUnlocks} />
          </CardContent>
        </Card>
      ) : null}
    </div>
  );
}

/** My Games: the library, sorted. */
export async function GamesSection({ sort }: { sort: GameSort }) {
  const result = await fetchGames(apiBaseUrl(), await token(), sort);
  if (!result.ok) return <Unavailable what="Your games" reason={failure(result)} />;
  const games = result.value;
  if (games.length === 0) {
    return (
      <div className="arcade-panel space-y-3 p-6 text-sm">
        <p className="font-medium">Library empty</p>
        <p className="text-muted-foreground">
          Games appear here after you link an account and its first synchronization finishes.
        </p>
        <Button asChild variant="outline" size="sm">
          <Link href="/accounts">Connected accounts</Link>
        </Button>
      </div>
    );
  }
  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <SortLinks current={sort} />
        <p className="text-sm text-muted-foreground">{formatCount(games.length)} games</p>
      </div>
      <GameList games={games} />
    </div>
  );
}

/** One game and its achievements; `part` selects one game of a collection. */
export async function GameDetailSection({
  accountId,
  gameId,
  filter,
  part,
}: {
  accountId: string;
  gameId: string;
  filter: AchievementFilter;
  part?: string;
}) {
  const result = await fetchGame(apiBaseUrl(), await token(), accountId, gameId);
  if (!result.ok) {
    if (result.kind === "problem" && result.problem.status === 404) notFound();
    return <Unavailable what="This game" reason={failure(result)} />;
  }
  const { game, achievements: all, collection } = result.value;
  const selected = collection?.parts.find((candidate) => candidate.key === part);
  const achievements = selected ? all.filter((achievement) => achievement.part === selected.key) : all;
  const title = selected?.title ?? game.title;
  const percent = valueOf(selected ? selected.completionPercent : game.completionPercent);
  const playtime = valueOf(game.playtimeMinutes);
  const played = lastPlayed(game.lastPlayedAt, game.playtimeMinutes);
  const unlocked = achievements.filter((achievement) => achievement.unlocked).length;
  const href = (target: { part?: string; show?: AchievementFilter }) => {
    const query = new URLSearchParams();
    if (target.part) query.set("part", target.part);
    if (target.show && target.show !== "all") query.set("show", target.show);
    const search = query.toString();
    return gameHref(accountId, gameId) + (search ? `?${search}` : "");
  };
  const filters: [AchievementFilter, string][] = [
    ["all", `All (${achievements.length})`],
    ["unlocked", `Unlocked (${unlocked})`],
    ["locked", `Locked (${achievements.length - unlocked})`],
  ];
  // The whole collection is listed game by game.
  const groups = collection && !selected
    ? collection.parts.map((candidate) => ({
        key: candidate.key,
        title: candidate.title,
        achievements: all.filter((achievement) => achievement.part === candidate.key),
      }))
    : null;

  return (
    <div className="space-y-8">
      <header className="flex flex-col gap-4 border-b pb-6 sm:flex-row sm:items-center">
        <ProviderImage url={game.iconUrl} size={64} />
        <div className="min-w-0 flex-1 space-y-2">
          <p className="arcade-label text-neon-cyan">
            {providerName(game.provider)}
            {selected ? ` · ${game.title}` : ""}
          </p>
          <h1 className="text-3xl font-semibold tracking-tight">{title}</h1>
          <p className="text-sm text-muted-foreground">
            {[
              game.platform,
              playtime !== undefined
                ? `${formatPlaytime(playtime)} played${collection ? " (whole collection)" : ""}`
                : null,
              played === "never"
                ? "never played"
                : played
                  ? `last played ${relativeTime(played.at)}`
                  : null,
            ]
              .filter(Boolean)
              .join(" · ")}
          </p>
          <div className="max-w-md">
            <CompletionBar percent={percent} label={`${title} completion`} />
          </div>
          {game.syncedAt ? (
            <p className="text-xs text-muted-foreground" title={exactTime(game.syncedAt)}>
              Synchronized {relativeTime(game.syncedAt)}.
            </p>
          ) : null}
        </div>
      </header>

      {collection ? (
        <section aria-labelledby="collection-title" className="space-y-3">
          <h2 id="collection-title" className="text-lg font-semibold">
            Games in this collection
          </h2>
          <ul className="grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
            {[
              {
                key: undefined,
                title: "Whole collection",
                total: valueOf(game.achievementsTotal) ?? 0,
                unlocked: valueOf(game.achievementsUnlocked) ?? 0,
                percent: valueOf(game.completionPercent),
              },
              ...collection.parts.map((candidate) => ({
                key: candidate.key,
                title: candidate.title,
                total: candidate.achievementsTotal,
                unlocked: candidate.achievementsUnlocked,
                percent: valueOf(candidate.completionPercent),
              })),
            ].map((entry) => {
              const current = entry.key === selected?.key;
              return (
                <li key={entry.key ?? "whole"}>
                  <Link
                    href={href({ part: entry.key, show: filter })}
                    aria-current={current ? "page" : undefined}
                    className={
                      current
                        ? "arcade-panel flex h-full flex-col gap-2 border-neon-purple/60 bg-muted p-3"
                        : "arcade-panel flex h-full flex-col gap-2 p-3 hover:bg-muted/40"
                    }
                  >
                    <span className="flex justify-between gap-2 text-sm">
                      <span className="truncate font-medium">{entry.title}</span>
                      <span className="shrink-0 font-mono text-xs text-muted-foreground">
                        {formatCount(entry.unlocked)} / {formatCount(entry.total)}
                      </span>
                    </span>
                    <CompletionBar percent={entry.percent} label={`${entry.title} completion`} />
                  </Link>
                </li>
              );
            })}
          </ul>
          <p className="text-xs text-muted-foreground">
            {collection.status === "draft"
              ? "The provider sells these games as one. The split comes from a draft mapping, inferred from the achievement list and not reviewed yet: an achievement may sit in the wrong game."
              : "The provider sells these games as one; a reviewed mapping splits its achievements."}{" "}
            Mapping {collection.mappingId} v{collection.mappingVersion}.
            {collection.stale > 0
              ? ` ${formatCount(collection.stale)} of its achievements are no longer listed by the provider.`
              : ""}
          </p>
        </section>
      ) : null}

      <section aria-labelledby="achievements-title" className="space-y-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <h2 id="achievements-title" className="text-lg font-semibold">
            Achievements
          </h2>
          <nav aria-label="Filter achievements" className="flex flex-wrap gap-2">
            {filters.map(([value, label]) => (
              <Link
                key={value}
                href={href({ part: selected?.key, show: value })}
                aria-current={value === filter ? "page" : undefined}
                className={
                  value === filter
                    ? "rounded-md border border-neon-purple/60 bg-muted px-3 py-1 text-sm"
                    : "rounded-md border px-3 py-1 text-sm hover:bg-muted"
                }
              >
                {label}
              </Link>
            ))}
          </nav>
        </div>
        {groups ? (
          groups.map((group) => (
            <section key={group.key} aria-label={group.title} className="space-y-2">
              <h3 className="arcade-label pt-2 text-neon-cyan">{group.title}</h3>
              <AchievementList achievements={group.achievements} filter={filter} />
            </section>
          ))
        ) : (
          <AchievementList achievements={achievements} filter={filter} />
        )}
      </section>
    </div>
  );
}
