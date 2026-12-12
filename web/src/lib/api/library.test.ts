import { describe, expect, it, vi } from "vitest";

import {
  fetchGames,
  fetchSummary,
  formatPlaytime,
  parseAchievement,
  parseField,
  parseGame,
  valueOf,
} from "@/lib/api/library";

const GAME = {
  account_id: "a1",
  provider_game_id: "g1",
  provider: "steam",
  title: "Neon Drift",
  platform: "PC",
  icon_url: "https://media.steampowered.com/steamcommunity/public/images/apps/1/x.jpg",
  cover_url: null,
  playtime_minutes: { status: "available", value: 754 },
  last_played_at: { status: "unavailable" },
  achievements_total: { status: "available", value: 8 },
  achievements_unlocked: { status: "available", value: 3 },
  completion_percent: { status: "available", value: 37.5 },
  synced_at: "2026-12-12T16:14:00Z",
};

describe("fields", () => {
  it("keeps the availability of every value", () => {
    const isNumber = (raw: unknown): raw is number => typeof raw === "number";
    expect(parseField({ status: "available", value: 3 }, isNumber)).toEqual({ status: "available", value: 3 });
    expect(parseField({ status: "not_synced" }, isNumber)).toEqual({ status: "not_synced" });
    expect(parseField({ status: "available", value: "3" }, isNumber)).toBeNull();
    expect(parseField({ status: "maybe" }, isNumber)).toBeNull();
    expect(valueOf({ status: "unsupported" })).toBeUndefined();
  });

  it("reads games without turning missing values into zeros", () => {
    const game = parseGame(GAME);
    expect(game?.completionPercent).toEqual({ status: "available", value: 37.5 });
    expect(game?.lastPlayedAt).toEqual({ status: "unavailable" });
    expect(parseGame({ ...GAME, icon_url: "http://insecure.example/x.jpg" })?.iconUrl).toBeNull();
    expect(parseGame({ ...GAME, title: 3 })).toBeNull();
  });

  it("drops achievement icons that are not https", () => {
    const achievement = parseAchievement({
      id: "x",
      name: { status: "available", value: "First Lap" },
      description: { status: "unavailable" },
      icon_url: { status: "available", value: "javascript:alert(1)" },
      locked_icon_url: { status: "unavailable" },
      hidden: { status: "available", value: true },
      global_unlock_rate: { status: "available", value: 12.5 },
      display_order: { status: "available", value: 0 },
      removed: false,
      unlocked: true,
      unlocked_at: { status: "unavailable" },
    });
    expect(achievement?.iconUrl).toEqual({ status: "unavailable" });
    expect(achievement?.unlockedAt).toEqual({ status: "unavailable" });
  });
});

describe("calls", () => {
  function jsonResponse(body: unknown): Response {
    return new Response(JSON.stringify(body), { headers: { "content-type": "application/json" } });
  }

  it("asks for the games in the requested order", async () => {
    const fetchImpl = vi.fn<typeof fetch>().mockResolvedValue(jsonResponse({ games: [GAME] }));
    const result = await fetchGames("http://api:8080", "t", "completion", { fetchImpl });
    expect(result.ok && result.value[0].title).toBe("Neon Drift");
    expect(String(fetchImpl.mock.calls[0][0])).toBe("http://api:8080/api/v1/me/games?sort=completion");
  });

  it("reads the summary, with no percentage when there are no achievements", async () => {
    const fetchImpl = vi.fn<typeof fetch>().mockResolvedValue(
      jsonResponse({
        accounts: 1,
        games: 0,
        games_played: 0,
        games_with_achievements: 0,
        perfect_games: 0,
        achievements_total: 0,
        achievements_unlocked: 0,
        completion_percent: null,
        playtime_minutes: 0,
        recent_unlocks: [],
      }),
    );
    const result = await fetchSummary("http://api:8080", "t", { fetchImpl });
    expect(result).toMatchObject({ ok: true, value: { accounts: 1, completionPercent: null } });
  });
});

describe("formatPlaytime", () => {
  it.each([
    [45, "45 min"],
    [90, "1.5 h"],
    [70428, "1,174 h"],
  ])("%d minutes is %s", (minutes, text) => {
    expect(formatPlaytime(minutes)).toBe(text);
  });
});
