import { CheckCircle2, EyeOff, Gamepad2, Lock } from "lucide-react";
import Link from "next/link";

import { Badge } from "@/components/ui/badge";
import {
  formatCount,
  formatPlaytime,
  formatRate,
  GAME_SORTS,
  lastPlayed,
  valueOf,
  type Achievement,
  type Game,
  type GameSort,
  type RecentUnlock,
} from "@/lib/api/library";
import { providerColor, providerName } from "@/lib/providers";
import { exactTime, relativeTime } from "@/lib/time";
import { cn } from "cn";

/** The page of a game. */
export function gameHref(accountId: string, providerGameId: string): string {
  return `/games/${encodeURIComponent(accountId)}/${encodeURIComponent(providerGameId)}`;
}

/** A provider image, shown as it is from the provider's CDN, or a neutral placeholder. */
export function ProviderImage({
  url,
  size,
  className,
  muted = false,
}: {
  url: string | null | undefined;
  size: number;
  className?: string;
  muted?: boolean;
}) {
  if (!url) {
    return (
      <span
        aria-hidden
        className={cn("grid shrink-0 place-items-center rounded-md bg-muted", className)}
        style={{ width: size, height: size }}
      >
        <Gamepad2 className="size-1/2 text-muted-foreground" />
      </span>
    );
  }
  return (
    // eslint-disable-next-line @next/next/no-img-element
    <img
      src={url}
      alt=""
      width={size}
      height={size}
      loading="lazy"
      referrerPolicy="no-referrer"
      className={cn("shrink-0 rounded-md", muted && "opacity-50 grayscale", className)}
    />
  );
}

/** A completion bar; without a percentage it says so instead of drawing an empty bar. */
export function CompletionBar({ percent, label }: { percent: number | undefined; label: string }) {
  if (percent === undefined) {
    return <p className="text-xs text-muted-foreground">No achievements to complete.</p>;
  }
  return (
    <div className="flex items-center gap-2">
      <div
        role="progressbar"
        aria-label={label}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={percent}
        className="h-2 flex-1 overflow-hidden rounded-full bg-muted"
      >
        <div
          className={cn("h-full rounded-full", percent >= 100 ? "bg-neon-yellow" : "bg-neon-purple")}
          style={{ width: `${Math.min(100, percent)}%` }}
        />
      </div>
      <span className="w-12 text-right font-mono text-xs">{percent}%</span>
    </div>
  );
}

function achievementCount(game: Game): string | undefined {
  const total = valueOf(game.achievementsTotal);
  const unlocked = valueOf(game.achievementsUnlocked);
  if (total === undefined || total === 0) return undefined;
  return `${formatCount(unlocked ?? 0)} / ${formatCount(total)}`;
}

/** Links that change the order of the game list. */
export function SortLinks({ current }: { current: GameSort }) {
  const labels: Record<GameSort, string> = {
    recent: "Recently played",
    title: "Title",
    completion: "Completion",
    playtime: "Playtime",
  };
  return (
    <nav aria-label="Sort games" className="flex flex-wrap gap-2">
      {GAME_SORTS.map((sort) => (
        <Link
          key={sort}
          href={sort === "recent" ? "/games" : `/games?sort=${sort}`}
          aria-current={sort === current ? "page" : undefined}
          className={cn(
            "rounded-md border px-3 py-1 text-sm transition-colors hover:bg-muted",
            sort === current && "border-neon-purple/60 bg-muted",
          )}
        >
          {labels[sort]}
        </Link>
      ))}
    </nav>
  );
}

/** The user's games, with their progress. */
export function GameList({ games }: { games: Game[] }) {
  return (
    <ul className="grid gap-3 md:grid-cols-2">
      {games.map((game) => {
        const percent = valueOf(game.completionPercent);
        const played = lastPlayed(game.lastPlayedAt, game.playtimeMinutes);
        const playtime = valueOf(game.playtimeMinutes);
        const counts = achievementCount(game);
        return (
          <li key={`${game.accountId}/${game.providerGameId}`}>
            <Link
              href={gameHref(game.accountId, game.providerGameId)}
              className="arcade-panel flex h-full flex-col gap-3 border-l-4 p-4"
              style={{ borderLeftColor: providerColor(game.provider) }}
            >
              <div className="flex items-start gap-3">
                <ProviderImage url={game.iconUrl} size={40} />
                <div className="min-w-0 flex-1">
                  <p className="truncate font-medium">{game.title}</p>
                  {game.collection ? (
                    <p className="truncate text-xs text-neon-cyan">
                      Collection · {game.collection.games} games
                    </p>
                  ) : null}
                  <p className="text-xs text-muted-foreground">
                    {providerName(game.provider)}
                    {game.platform ? ` · ${game.platform}` : ""}
                    {playtime !== undefined && playtime > 0 ? ` · ${formatPlaytime(playtime)}` : ""}
                  </p>
                </div>
                {percent !== undefined && percent >= 100 ? (
                  <Badge className="shrink-0 bg-neon-yellow/20 text-neon-yellow">Perfect</Badge>
                ) : null}
              </div>
              <CompletionBar percent={percent} label={`${game.title} completion`} />
              <p className="flex justify-between gap-2 text-xs text-muted-foreground">
                <span>{counts ? `${counts} achievements` : " "}</span>
                {played === "never" ? <span>Never played</span> : null}
                {played && played !== "never" ? (
                  <span title={exactTime(played.at)}>Played {relativeTime(played.at)}</span>
                ) : null}
              </p>
            </Link>
          </li>
        );
      })}
    </ul>
  );
}

export type AchievementFilter = "all" | "unlocked" | "locked";

/** A game's achievements: unlocked ones with their time, hidden ones without inventing a text. */
export function AchievementList({
  achievements,
  filter,
}: {
  achievements: Achievement[];
  filter: AchievementFilter;
}) {
  const shown = achievements.filter(
    (achievement) =>
      filter === "all" || (filter === "unlocked" ? achievement.unlocked : !achievement.unlocked),
  );
  if (shown.length === 0) {
    return (
      <p className="arcade-panel p-5 text-sm text-muted-foreground">
        {filter === "unlocked"
          ? "No achievement unlocked yet."
          : filter === "locked"
            ? "Every achievement is unlocked."
            : "This game has no achievements."}
      </p>
    );
  }
  return (
    <ul className="grid gap-2">
      {shown.map((achievement) => {
        const name = valueOf(achievement.name) ?? "Unnamed achievement";
        const description = valueOf(achievement.description);
        const hidden = valueOf(achievement.hidden) === true;
        const rate = valueOf(achievement.globalUnlockRate);
        const unlockedAt = achievement.unlockedAt ? valueOf(achievement.unlockedAt) : undefined;
        const icon = achievement.unlocked
          ? valueOf(achievement.iconUrl)
          : (valueOf(achievement.lockedIconUrl) ?? valueOf(achievement.iconUrl));
        return (
          <li
            key={achievement.id}
            className={cn(
              "arcade-panel flex items-center gap-3 p-3",
              !achievement.unlocked && "opacity-80",
            )}
          >
            <ProviderImage url={icon} size={48} muted={!achievement.unlocked && !valueOf(achievement.lockedIconUrl)} />
            <div className="min-w-0 flex-1 space-y-0.5">
              <p className="flex flex-wrap items-center gap-2 font-medium">
                {name}
                {hidden ? (
                  <Badge variant="outline" className="gap-1 font-normal">
                    <EyeOff aria-hidden className="size-3" />
                    Hidden
                  </Badge>
                ) : null}
                {achievement.removed ? (
                  <Badge variant="outline" className="font-normal">
                    Removed by the provider
                  </Badge>
                ) : null}
              </p>
              <p className="text-sm text-muted-foreground">
                {description ??
                  (hidden
                    ? "Hidden achievement: the provider does not share its description."
                    : "No description from the provider.")}
              </p>
              {rate !== undefined ? (
                <p className="text-xs text-muted-foreground">
                  {formatRate(rate)}% of players have it{rate < 5 ? ": rare" : ""}
                </p>
              ) : null}
            </div>
            <div className="shrink-0 text-right text-xs">
              {achievement.unlocked ? (
                <span className="flex items-center gap-1 text-success">
                  <CheckCircle2 aria-hidden className="size-4" />
                  {unlockedAt ? (
                    <span title={exactTime(unlockedAt)}>{relativeTime(unlockedAt)}</span>
                  ) : (
                    "Unlocked"
                  )}
                </span>
              ) : (
                <span className="flex items-center gap-1 text-muted-foreground">
                  <Lock aria-hidden className="size-4" />
                  Locked
                </span>
              )}
            </div>
          </li>
        );
      })}
    </ul>
  );
}

/** The latest unlocks across the user's games. */
export function RecentUnlockList({ unlocks }: { unlocks: RecentUnlock[] }) {
  if (unlocks.length === 0) {
    return <p className="text-sm text-muted-foreground">No unlock with a known time yet.</p>;
  }
  return (
    <ul className="divide-y">
      {unlocks.map((unlock) => (
        <li key={`${unlock.providerGameId}/${unlock.unlockedAt}/${unlock.achievementName}`}>
          <Link
            href={gameHref(unlock.accountId, unlock.providerGameId)}
            className="flex items-center gap-3 py-2.5 hover:bg-muted/40"
          >
            <ProviderImage url={unlock.iconUrl} size={36} />
            <span className="min-w-0 flex-1">
              <span className="block truncate text-sm font-medium">
                {unlock.achievementName ?? "Unnamed achievement"}
              </span>
              <span className="block truncate text-xs text-muted-foreground">{unlock.gameTitle}</span>
            </span>
            <span className="shrink-0 text-xs text-muted-foreground" title={exactTime(unlock.unlockedAt)}>
              {relativeTime(unlock.unlockedAt)}
            </span>
          </Link>
        </li>
      ))}
    </ul>
  );
}

