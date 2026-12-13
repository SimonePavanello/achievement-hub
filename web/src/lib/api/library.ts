/**
 * The signed-in user's synchronized games: `/api/v1/me/summary`, `/api/v1/me/games` and
 * `/api/v1/me/accounts/{account}/games/{game}`.
 *
 * Pure module (no Next.js imports) so it can be unit-tested. Optional values arrive as `Field`
 * objects and stay that way: a value the provider did not give is never turned into a zero.
 *
 * A collection (one provider game bundling several games) is listed as the provider lists it; its
 * page splits the achievements into the games it contains.
 */

import { request, type ApiResult, type RequestOptions } from "@/lib/api/auth";

/** A value with its availability, as the API reports it. */
export type Field<T> =
  | { status: "available"; value: T }
  | { status: "unavailable" | "unsupported" | "not_synced" };

/** The value of a field, or `undefined` when there is none. */
export function valueOf<T>(field: Field<T>): T | undefined {
  return field.status === "available" ? field.value : undefined;
}

export interface Game {
  accountId: string;
  providerGameId: string;
  provider: string;
  title: string;
  platform: string | null;
  iconUrl: string | null;
  playtimeMinutes: Field<number>;
  lastPlayedAt: Field<string>;
  achievementsTotal: Field<number>;
  achievementsUnlocked: Field<number>;
  completionPercent: Field<number>;
  syncedAt: string | null;
  /** Set when the game is a collection that a mapping splits into several games. */
  collection: GameCollection | null;
}

/** `draft`: inferred from the achievement list, to be reviewed. */
export type MappingStatus = "draft" | "confirmed";

/** Key of the part holding the achievements no game of the mapping claims. */
export const OTHER_PART = "other";

/** A collection: the provider sells several games as one. */
export interface GameCollection {
  mappingId: string;
  mappingVersion: string;
  status: MappingStatus;
  /** Number of games in the collection. */
  games: number;
}

/** One game of a collection, on the collection's page. */
export interface CollectionPart {
  key: string;
  title: string;
  achievementsTotal: number;
  achievementsUnlocked: number;
  completionPercent: Field<number>;
}

export interface CollectionDetail {
  mappingId: string;
  mappingVersion: string;
  status: MappingStatus;
  parts: CollectionPart[];
  /** Achievements of the mapping the provider no longer lists. */
  stale: number;
}

export interface Achievement {
  id: string;
  name: Field<string>;
  description: Field<string>;
  iconUrl: Field<string>;
  lockedIconUrl: Field<string>;
  hidden: Field<boolean>;
  globalUnlockRate: Field<number>;
  removed: boolean;
  unlocked: boolean;
  /** Only for unlocked achievements. */
  unlockedAt: Field<string> | null;
  /** For a collection: key of the game it belongs to. */
  part: string | null;
}

export interface GameDetail {
  game: Game;
  achievements: Achievement[];
  collection: CollectionDetail | null;
}

export interface RecentUnlock {
  accountId: string;
  providerGameId: string;
  gameTitle: string;
  achievementName: string | null;
  iconUrl: string | null;
  unlockedAt: string;
}

export interface Summary {
  accounts: number;
  games: number;
  gamesPlayed: number;
  gamesWithAchievements: number;
  perfectGames: number;
  achievementsTotal: number;
  achievementsUnlocked: number;
  completionPercent: number | null;
  playtimeMinutes: number;
  recentUnlocks: RecentUnlock[];
}

export const GAME_SORTS = ["recent", "title", "completion", "playtime"] as const;
export type GameSort = (typeof GAME_SORTS)[number];

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function parseList<T>(value: unknown, parse: (item: unknown) => T | null): T[] | null {
  if (!Array.isArray(value)) return null;
  const items = value.map(parse);
  return items.some((item) => item === null) ? null : (items as T[]);
}

function nullableString(value: unknown): string | null | undefined {
  if (value === null) return null;
  return typeof value === "string" ? value : undefined;
}

/** Only https URLs are shown. */
function httpsUrl(value: string | null | undefined): string | null {
  if (!value) return null;
  try {
    return new URL(value).protocol === "https:" ? value : null;
  } catch {
    return null;
  }
}

function count(value: unknown): number | null {
  return typeof value === "number" && Number.isFinite(value) && value >= 0 ? value : null;
}

/** Reads a `Field`; `null` when malformed. */
export function parseField<T>(value: unknown, isValue: (raw: unknown) => raw is T): Field<T> | null {
  if (!isRecord(value)) return null;
  switch (value.status) {
    case "available":
      return isValue(value.value) ? { status: "available", value: value.value } : null;
    case "unavailable":
    case "unsupported":
    case "not_synced":
      return { status: value.status };
    default:
      return null;
  }
}

const isNumber = (raw: unknown): raw is number => typeof raw === "number" && Number.isFinite(raw);
const isString = (raw: unknown): raw is string => typeof raw === "string";
const isBoolean = (raw: unknown): raw is boolean => typeof raw === "boolean";
const isHttpsUrl = (raw: unknown): raw is string => typeof raw === "string" && httpsUrl(raw) !== null;

/** A URL field whose value is not https becomes `unavailable`. */
function urlField(value: unknown): Field<string> | null {
  const field = parseField(value, isString);
  if (field?.status === "available" && !isHttpsUrl(field.value)) return { status: "unavailable" };
  return field;
}

function mappingStatus(value: unknown): MappingStatus | null {
  return value === "draft" || value === "confirmed" ? value : null;
}

/** `null` for a game that is not part of a collection, `undefined` when malformed. */
function parseGameCollection(value: unknown): GameCollection | null | undefined {
  if (value === null || value === undefined) return null;
  if (!isRecord(value)) return undefined;
  const status = mappingStatus(value.status);
  const games = count(value.games);
  if (
    typeof value.mapping_id !== "string" ||
    typeof value.mapping_version !== "string" ||
    !status ||
    games === null
  ) {
    return undefined;
  }
  return {
    mappingId: value.mapping_id,
    mappingVersion: value.mapping_version,
    status,
    games,
  };
}

function parseCollectionPart(value: unknown): CollectionPart | null {
  if (!isRecord(value)) return null;
  const total = count(value.achievements_total);
  const unlocked = count(value.achievements_unlocked);
  const completionPercent = parseField(value.completion_percent, isNumber);
  if (
    typeof value.key !== "string" ||
    typeof value.title !== "string" ||
    total === null ||
    unlocked === null ||
    !completionPercent
  ) {
    return null;
  }
  return {
    key: value.key,
    title: value.title,
    achievementsTotal: total,
    achievementsUnlocked: unlocked,
    completionPercent,
  };
}

/** `null` for a game that is not a collection, `undefined` when malformed. */
function parseCollectionDetail(value: unknown): CollectionDetail | null | undefined {
  if (value === null || value === undefined) return null;
  if (!isRecord(value)) return undefined;
  const status = mappingStatus(value.status);
  const parts = parseList(value.parts, parseCollectionPart);
  const stale = count(value.stale);
  if (
    typeof value.mapping_id !== "string" ||
    typeof value.mapping_version !== "string" ||
    !status ||
    !parts ||
    stale === null
  ) {
    return undefined;
  }
  return {
    mappingId: value.mapping_id,
    mappingVersion: value.mapping_version,
    status,
    parts,
    stale,
  };
}

export function parseGame(value: unknown): Game | null {
  if (!isRecord(value)) return null;
  const { account_id: accountId, provider_game_id: providerGameId, provider, title } = value;
  const platform = nullableString(value.platform);
  const iconUrl = nullableString(value.icon_url);
  const syncedAt = nullableString(value.synced_at);
  const playtimeMinutes = parseField(value.playtime_minutes, isNumber);
  const lastPlayedAt = parseField(value.last_played_at, isString);
  const achievementsTotal = parseField(value.achievements_total, isNumber);
  const achievementsUnlocked = parseField(value.achievements_unlocked, isNumber);
  const completionPercent = parseField(value.completion_percent, isNumber);
  const collection = parseGameCollection(value.collection);
  if (
    collection === undefined ||
    typeof accountId !== "string" ||
    typeof providerGameId !== "string" ||
    typeof provider !== "string" ||
    typeof title !== "string" ||
    platform === undefined ||
    iconUrl === undefined ||
    syncedAt === undefined ||
    !playtimeMinutes ||
    !lastPlayedAt ||
    !achievementsTotal ||
    !achievementsUnlocked ||
    !completionPercent
  ) {
    return null;
  }
  return {
    accountId,
    providerGameId,
    provider,
    title,
    platform,
    iconUrl: httpsUrl(iconUrl),
    playtimeMinutes,
    lastPlayedAt,
    achievementsTotal,
    achievementsUnlocked,
    completionPercent,
    syncedAt,
    collection,
  };
}

export function parseAchievement(value: unknown): Achievement | null {
  if (!isRecord(value)) return null;
  const name = parseField(value.name, isString);
  const description = parseField(value.description, isString);
  const iconUrl = urlField(value.icon_url);
  const lockedIconUrl = urlField(value.locked_icon_url);
  const hidden = parseField(value.hidden, isBoolean);
  const globalUnlockRate = parseField(value.global_unlock_rate, isNumber);
  const unlockedAt = value.unlocked_at === null ? null : parseField(value.unlocked_at, isString);
  const part = nullableString(value.part ?? null);
  if (
    part === undefined ||
    typeof value.id !== "string" ||
    typeof value.removed !== "boolean" ||
    typeof value.unlocked !== "boolean" ||
    !name ||
    !description ||
    !iconUrl ||
    !lockedIconUrl ||
    !hidden ||
    !globalUnlockRate ||
    (value.unlocked_at !== null && !unlockedAt)
  ) {
    return null;
  }
  return {
    id: value.id,
    name,
    description,
    iconUrl,
    lockedIconUrl,
    hidden,
    globalUnlockRate,
    removed: value.removed,
    unlocked: value.unlocked,
    unlockedAt,
    part,
  };
}

function parseGameList(value: unknown): Game[] | null {
  return isRecord(value) ? parseList(value.games, parseGame) : null;
}

function parseGameDetail(value: unknown): GameDetail | null {
  if (!isRecord(value)) return null;
  const game = parseGame(value.game);
  const achievements = parseList(value.achievements, parseAchievement);
  const collection = parseCollectionDetail(value.collection);
  return game && achievements && collection !== undefined ? { game, achievements, collection } : null;
}

function parseRecentUnlock(value: unknown): RecentUnlock | null {
  if (!isRecord(value)) return null;
  const achievementName = nullableString(value.achievement_name);
  const iconUrl = nullableString(value.icon_url);
  if (
    typeof value.account_id !== "string" ||
    typeof value.provider_game_id !== "string" ||
    typeof value.game_title !== "string" ||
    typeof value.unlocked_at !== "string" ||
    achievementName === undefined ||
    iconUrl === undefined
  ) {
    return null;
  }
  return {
    accountId: value.account_id,
    providerGameId: value.provider_game_id,
    gameTitle: value.game_title,
    achievementName,
    iconUrl: httpsUrl(iconUrl),
    unlockedAt: value.unlocked_at,
  };
}

export function parseSummary(value: unknown): Summary | null {
  if (!isRecord(value)) return null;
  const numbers = [
    value.accounts,
    value.games,
    value.games_played,
    value.games_with_achievements,
    value.perfect_games,
    value.achievements_total,
    value.achievements_unlocked,
    value.playtime_minutes,
  ].map(count);
  const completion = value.completion_percent;
  const recentUnlocks = parseList(value.recent_unlocks, parseRecentUnlock);
  if (
    numbers.some((number) => number === null) ||
    (completion !== null && count(completion) === null) ||
    !recentUnlocks
  ) {
    return null;
  }
  const [
    accounts,
    games,
    gamesPlayed,
    gamesWithAchievements,
    perfectGames,
    achievementsTotal,
    achievementsUnlocked,
    playtimeMinutes,
  ] = numbers as number[];
  return {
    accounts,
    games,
    gamesPlayed,
    gamesWithAchievements,
    perfectGames,
    achievementsTotal,
    achievementsUnlocked,
    completionPercent: completion as number | null,
    playtimeMinutes,
    recentUnlocks,
  };
}

/** Totals and the latest unlocks. */
export function fetchSummary(
  baseUrl: string,
  token: string,
  options?: RequestOptions,
): Promise<ApiResult<Summary>> {
  return request(baseUrl, { method: "GET", path: "/api/v1/me/summary", token, parse: parseSummary }, options);
}

/** Every game of the user's accounts. */
export function fetchGames(
  baseUrl: string,
  token: string,
  sort: GameSort,
  options?: RequestOptions,
): Promise<ApiResult<Game[]>> {
  return request(
    baseUrl,
    { method: "GET", path: `/api/v1/me/games?sort=${sort}`, token, parse: parseGameList },
    options,
  );
}

/** One game with its achievements. */
export function fetchGame(
  baseUrl: string,
  token: string,
  accountId: string,
  gameId: string,
  options?: RequestOptions,
): Promise<ApiResult<GameDetail>> {
  return request(
    baseUrl,
    {
      method: "GET",
      path: `/api/v1/me/accounts/${encodeURIComponent(accountId)}/games/${encodeURIComponent(gameId)}`,
      token,
      parse: parseGameDetail,
    },
    options,
  );
}

/** `1,234 h` or `45 min`, from minutes. */
export function formatPlaytime(minutes: number): string {
  if (minutes < 60) return `${minutes} min`;
  const hours = Math.round(minutes / 6) / 10;
  return `${new Intl.NumberFormat("en", { maximumFractionDigits: hours < 10 ? 1 : 0 }).format(hours)} h`;
}

export function formatCount(value: number): string {
  return new Intl.NumberFormat("en").format(value);
}

/** A share of players: `76.8`, `5`, or `<0.1` for very rare achievements. */
export function formatRate(percent: number): string {
  if (percent > 0 && percent < 0.1) return "<0.1";
  return new Intl.NumberFormat("en", { maximumFractionDigits: 1 }).format(percent);
}

/**
 * Whether the game was played: the time when known; "never" only when the provider reports no
 * last play time and no playtime; `null` otherwise (nothing is guessed). RetroAchievements, for
 * example, reports the last play time of recent games only, but playtime for every game.
 */
export function lastPlayed(
  lastPlayedAt: Field<string>,
  playtimeMinutes: Field<number>,
): { at: string } | "never" | null {
  if (lastPlayedAt.status === "available") return { at: lastPlayedAt.value };
  const played = playtimeMinutes.status === "available" && playtimeMinutes.value > 0;
  return lastPlayedAt.status === "unavailable" && !played ? "never" : null;
}
