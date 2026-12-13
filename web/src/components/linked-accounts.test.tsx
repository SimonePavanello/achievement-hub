import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import { LinkedAccountList, relativeTime } from "@/components/linked-accounts";
import type { GamingAccount } from "@/lib/api/accounts";

const account: GamingAccount = {
  id: "0193b1c2-7d4e-7000-8000-000000000001",
  provider: "steam",
  externalId: "76561198000000042",
  displayName: "Pixel Pilgrim",
  avatarUrl: null,
  profileUrl: "https://steamcommunity.com/id/pixelpilgrim/",
  ownership: "verified",
  status: "active",
  linkedAt: "2026-12-12T10:00:00Z",
  lastSyncedAt: null,
  sync: null,
};

describe("LinkedAccountList", () => {
  it("explains that nothing is linked yet", () => {
    render(<LinkedAccountList accounts={[]} unlinkAction={vi.fn()} syncAction={vi.fn()} />);
    expect(screen.getByText(/No gaming account is linked yet/)).toBeInTheDocument();
  });

  it("shows the account without inventing sync data", () => {
    render(<LinkedAccountList accounts={[account]} unlinkAction={vi.fn()} syncAction={vi.fn()} />);
    expect(screen.getByText("Pixel Pilgrim")).toBeInTheDocument();
    expect(screen.getByText("76561198000000042")).toBeInTheDocument();
    expect(screen.getByText(/Not synchronized yet/)).toBeInTheDocument();
    expect(screen.getByText(/Linked Dec 12, 2026, verified by signing in/)).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Profile" })).toHaveAttribute("rel", "noreferrer noopener");
  });

  it("says when an account is a public profile", () => {
    render(
      <LinkedAccountList
        accounts={[{ ...account, provider: "retroachievements", ownership: "public_profile" }]}
        unlinkAction={vi.fn()}
        syncAction={vi.fn()}
      />,
    );
    expect(
      screen.getByText(/Linked Dec 12, 2026 as a public profile \(not verified\)/),
    ).toBeInTheDocument();
  });

  it("unlinks only after a confirmation", async () => {
    const action = vi.fn(async (formData: FormData) => {
      expect(formData.get("account")).toBe(account.id);
    });
    render(<LinkedAccountList accounts={[account]} unlinkAction={action} syncAction={vi.fn()} />);

    await userEvent.click(screen.getByRole("button", { name: "Unlink" }));
    expect(screen.getByText(/Its synchronized data is deleted/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(action).not.toHaveBeenCalled();

    await userEvent.click(screen.getByRole("button", { name: "Unlink" }));
    await userEvent.click(screen.getByRole("button", { name: "Unlink" }));
    expect(action).toHaveBeenCalledOnce();
  });
});

describe("synchronization", () => {
  const now = Date.now();
  const iso = (offsetSeconds: number) => new Date(now + offsetSeconds * 1000).toISOString();

  it("offers to sync now and says when it is running", async () => {
    const action = vi.fn(async (formData: FormData) => {
      expect(formData.get("account")).toBe(account.id);
    });
    const { rerender } = render(
      <LinkedAccountList accounts={[account]} unlinkAction={vi.fn()} syncAction={action} />,
    );
    await userEvent.click(screen.getByRole("button", { name: "Sync now" }));
    expect(action).toHaveBeenCalledOnce();

    const running = {
      ...account,
      sync: {
        job: { status: "running" as const, trigger: "manual" as const, runAfter: iso(0), attempts: 1, lastError: null },
        lastRun: null,
      },
    };
    rerender(<LinkedAccountList accounts={[running]} unlinkAction={vi.fn()} syncAction={action} />);
    expect(screen.getByRole("button", { name: "Syncing…" })).toBeDisabled();
    expect(screen.getByText(/Synchronizing now/)).toBeInTheDocument();
  });

  it("reports the last run and waiting retries as they are", () => {
    const synced = {
      ...account,
      lastSyncedAt: iso(-600),
      sync: {
        job: {
          status: "queued" as const,
          trigger: "scheduled" as const,
          runAfter: iso(1800),
          attempts: 1,
          lastError: "rate limited by the provider",
        },
        lastRun: {
          status: "partial" as const,
          mode: "full" as const,
          startedAt: iso(-900),
          finishedAt: iso(-600),
          gamesSynced: 136,
          achievementsUpserted: 4200,
          unlocksRecorded: 1,
          apiCalls: 400,
          errorKind: "game_errors",
          errorMessage: "2 game(s) could not be synchronized: A, B",
        },
      },
    };
    render(<LinkedAccountList accounts={[synced]} unlinkAction={vi.fn()} syncAction={vi.fn()} />);
    expect(screen.getByText(/Waiting to retry in 30 minutes: rate limited/)).toBeInTheDocument();
    expect(screen.getByText(/Partly synchronized: 136 games updated, 1 unlock recorded/)).toBeInTheDocument();
    expect(screen.getByText("10 minutes ago")).toHaveAttribute("title", expect.stringContaining("UTC"));
  });

  it("writes relative times", () => {
    expect(relativeTime(iso(-30), now)).toBe("this minute");
    expect(relativeTime(iso(-7200), now)).toBe("2 hours ago");
    expect(relativeTime(iso(86_400 * 2), now)).toBe("in 2 days");
  });
});
