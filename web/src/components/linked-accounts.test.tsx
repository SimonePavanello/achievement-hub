import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import { LinkedAccountList } from "@/components/linked-accounts";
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
};

describe("LinkedAccountList", () => {
  it("explains that nothing is linked yet", () => {
    render(<LinkedAccountList accounts={[]} unlinkAction={vi.fn()} />);
    expect(screen.getByText(/No gaming account is linked yet/)).toBeInTheDocument();
  });

  it("shows the account without inventing sync data", () => {
    render(<LinkedAccountList accounts={[account]} unlinkAction={vi.fn()} />);
    expect(screen.getByText("Pixel Pilgrim")).toBeInTheDocument();
    expect(screen.getByText("76561198000000042")).toBeInTheDocument();
    expect(screen.getByText(/Not synchronized yet/)).toBeInTheDocument();
    expect(screen.getByText(/Linked Dec 12, 2026, verified by signing in/)).toBeInTheDocument();
    expect(screen.getByRole("link", { name: "Profile" })).toHaveAttribute("rel", "noreferrer noopener");
  });

  it("unlinks only after a confirmation", async () => {
    const action = vi.fn(async (formData: FormData) => {
      expect(formData.get("account")).toBe(account.id);
    });
    render(<LinkedAccountList accounts={[account]} unlinkAction={action} />);

    await userEvent.click(screen.getByRole("button", { name: "Unlink" }));
    expect(screen.getByText(/Its synchronized data is deleted/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(action).not.toHaveBeenCalled();

    await userEvent.click(screen.getByRole("button", { name: "Unlink" }));
    await userEvent.click(screen.getByRole("button", { name: "Unlink" }));
    expect(action).toHaveBeenCalledOnce();
  });
});
