import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { AchievementList, CompletionBar, GameList } from "@/components/library-views";
import type { Achievement, Game } from "@/lib/api/library";

const game: Game = {
  accountId: "a1",
  providerGameId: "g1",
  provider: "steam",
  title: "Neon Drift",
  platform: "PC",
  iconUrl: null,
  playtimeMinutes: { status: "available", value: 754 },
  lastPlayedAt: { status: "unavailable" },
  achievementsTotal: { status: "available", value: 8 },
  achievementsUnlocked: { status: "available", value: 3 },
  completionPercent: { status: "available", value: 37.5 },
  syncedAt: null,
  collection: null,
};

function achievement(overrides: Partial<Achievement>): Achievement {
  return {
    id: "x",
    name: { status: "available", value: "First Lap" },
    description: { status: "available", value: "Finish your first race." },
    iconUrl: { status: "unavailable" },
    lockedIconUrl: { status: "unavailable" },
    hidden: { status: "available", value: false },
    globalUnlockRate: { status: "available", value: 87.5 },
    removed: false,
    unlocked: false,
    unlockedAt: null,
    part: null,
    ...overrides,
  };
}

describe("GameList", () => {
  it("links each game to its page with its progress", () => {
    render(<GameList games={[game]} />);
    const link = screen.getByRole("link", { name: /Neon Drift/ });
    expect(link).toHaveAttribute("href", "/games/a1/g1");
    expect(within(link).getByRole("progressbar", { name: "Neon Drift completion" })).toHaveAttribute(
      "aria-valuenow",
      "37.5",
    );
    expect(within(link).getByText("3 / 8 achievements")).toBeInTheDocument();
    expect(within(link).getByText(/13 h/)).toBeInTheDocument();
    expect(
      within(link).queryByText("Never played"),
      "13 hours of playtime: played, even without a last play time",
    ).not.toBeInTheDocument();
  });

  it("says a game was never played only when nothing shows it was", () => {
    render(<GameList games={[{ ...game, playtimeMinutes: { status: "available", value: 0 } }]} />);
    expect(screen.getByText("Never played")).toBeInTheDocument();
  });

  it("lists a collection as one game and says how many it contains", () => {
    render(
      <GameList
        games={[
          {
            ...game,
            title: "Spyro Reignited Trilogy",
            collection: {
              mappingId: "spyro-reignited-trilogy",
              mappingVersion: "1.0.0",
              status: "draft",
              games: 3,
            },
          },
        ]}
      />,
    );
    const link = screen.getByRole("link", { name: /Spyro Reignited Trilogy/ });
    expect(link).toHaveAttribute("href", "/games/a1/g1");
    expect(within(link).getByText("Collection · 3 games")).toBeInTheDocument();
    expect(within(link).getByText(/13 h/)).toBeInTheDocument();
  });

  it("does not claim a game was never played when the provider does not report it", () => {
    render(
      <GameList
        games={[
          {
            ...game,
            provider: "retroachievements",
            playtimeMinutes: { status: "unsupported" },
            lastPlayedAt: { status: "unsupported" },
          },
        ]}
      />,
    );
    const link = screen.getByRole("link", { name: /Neon Drift/ });
    expect(within(link).queryByText(/played/i)).not.toBeInTheDocument();
  });

  it("does not draw a bar for games without achievements", () => {
    render(<CompletionBar percent={undefined} label="x" />);
    expect(screen.queryByRole("progressbar")).not.toBeInTheDocument();
    expect(screen.getByText("No achievements to complete.")).toBeInTheDocument();
  });
});

describe("AchievementList", () => {
  const unlocked = achievement({
    id: "a",
    unlocked: true,
    unlockedAt: { status: "available", value: new Date(Date.now() - 7_200_000).toISOString() },
  });
  const hidden = achievement({
    id: "b",
    name: { status: "available", value: "Secret Route" },
    description: { status: "unavailable" },
    hidden: { status: "available", value: true },
    globalUnlockRate: { status: "available", value: 0.8 },
  });

  it("says when the provider withholds a description instead of inventing one", () => {
    render(<AchievementList achievements={[unlocked, hidden]} filter="all" />);
    expect(screen.getByText("Hidden achievement: the provider does not share its description.")).toBeInTheDocument();
    expect(screen.getByText("0.8% of players have it: rare")).toBeInTheDocument();
    expect(screen.getByText("2 hours ago")).toBeInTheDocument();
    expect(screen.getByText("Locked")).toBeInTheDocument();
  });

  it("rounds the share of players", () => {
    render(
      <AchievementList
        achievements={[
          achievement({ id: "r", globalUnlockRate: { status: "available", value: 76.82011224025482 } }),
          achievement({ id: "s", globalUnlockRate: { status: "available", value: 0.04 } }),
        ]}
        filter="all"
      />,
    );
    expect(screen.getByText("76.8% of players have it")).toBeInTheDocument();
    expect(screen.getByText("<0.1% of players have it: rare")).toBeInTheDocument();
  });

  it("filters unlocked and locked achievements", () => {
    const { rerender } = render(<AchievementList achievements={[unlocked, hidden]} filter="unlocked" />);
    expect(screen.queryByText("Secret Route")).not.toBeInTheDocument();
    rerender(<AchievementList achievements={[unlocked]} filter="locked" />);
    expect(screen.getByText("Every achievement is unlocked.")).toBeInTheDocument();
  });
});
