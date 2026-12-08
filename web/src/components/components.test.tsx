import { render, screen, within } from "@testing-library/react";
import { Gamepad2 } from "lucide-react";
import { describe, expect, it } from "vitest";

import { EmptyState } from "@/components/empty-state";
import { ProviderStatusBadge } from "@/components/provider-status-badge";
import { StatTile } from "@/components/stat-tile";
import { SystemStatusView } from "@/components/system-status-view";

describe("ProviderStatusBadge", () => {
  it("conveys the status as text, not only colour", () => {
    render(<ProviderStatusBadge status="unavailable" />);
    expect(screen.getByText("Unavailable")).toBeInTheDocument();
  });
});

describe("StatTile", () => {
  it("shows no invented number when there is no data", () => {
    render(<StatTile label="Games" icon={Gamepad2} emptyHint="Connect an account." />);
    expect(screen.queryByText("0")).not.toBeInTheDocument();
    expect(screen.getByText(/No data\./)).toBeInTheDocument();
    expect(screen.getByText("Connect an account.")).toBeInTheDocument();
  });

  it("shows the value when there is data", () => {
    render(<StatTile label="Games" icon={Gamepad2} value="42" emptyHint="unused" />);
    expect(screen.getByText("42")).toBeInTheDocument();
    expect(screen.queryByText("unused")).not.toBeInTheDocument();
  });
});

describe("EmptyState", () => {
  it("renders a labelled region with its explanation", () => {
    render(<EmptyState title="Library empty" description="Connect an account first." />);
    const region = screen.getByRole("region", { name: "Library empty" });
    expect(within(region).getByText("Connect an account first.")).toBeInTheDocument();
  });
});

describe("SystemStatusView", () => {
  it("shows API and database as online", () => {
    render(
      <SystemStatusView
        status={{
          state: "online",
          version: "0.1.0",
          checks: [{ name: "database", status: "up", latencyMs: 4 }],
        }}
      />,
    );
    expect(screen.getAllByText("Online")).toHaveLength(2);
    expect(screen.getByText("v0.1.0")).toBeInTheDocument();
    expect(screen.getByText("4 ms")).toBeInTheDocument();
  });

  it("does not guess the database state when the API is offline", () => {
    render(<SystemStatusView status={{ state: "offline", reason: "The API is not reachable." }} />);
    expect(screen.getByText("Offline")).toBeInTheDocument();
    expect(screen.getByText("Unknown")).toBeInTheDocument();
    expect(screen.getByText("The API is not reachable.")).toBeInTheDocument();
  });
});
