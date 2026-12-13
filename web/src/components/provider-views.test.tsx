import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import {
  ProviderCatalog,
  ProviderList,
  ProvidersUnavailable,
} from "@/components/provider-views";
import type { Provider } from "@/lib/api/providers";

const base: Omit<Provider, "id" | "name" | "status"> = {
  summary: "Summary.",
  unavailableReason: null,
  authMethods: [],
  capabilities: [],
  metrics: [],
  documentationUrl: null,
  termsUrl: null,
  roadmap: null,
  setup: null,
};

const steam: Provider = {
  ...base,
  id: "steam",
  name: "Steam",
  status: "planned",
  authMethods: ["openid2"],
  capabilities: ["achievement_schema", "global_rarity"],
  documentationUrl: "https://partner.steamgames.com/doc/webapi_overview",
  roadmap: "Milestone 3",
};

const readySetup = {
  enabled: true,
  configured: true,
  missingSettings: [],
  linkable: true,
  linkMethod: "redirect" as const,
  linkForm: [],
};

const retro: Provider = {
  ...base,
  id: "retroachievements",
  name: "RetroAchievements",
  status: "planned",
  authMethods: ["public_profile"],
  capabilities: ["achievement_schema", "achievement_points", "hardcore_mode"],
  metrics: [
    { kind: "retroachievements:points", label: "Points" },
    { kind: "retroachievements:retropoints", label: "RetroPoints" },
  ],
};

const psn: Provider = {
  ...base,
  id: "playstation",
  name: "PlayStation Network",
  status: "unavailable",
  unavailableReason: "Sony offers no public trophy API.",
  roadmap: "Re-evaluated in Milestone 7",
};

describe("ProviderList", () => {
  it("shows every provider with a text status", () => {
    render(<ProviderList providers={[steam, psn]} />);
    const items = screen.getAllByRole("listitem");
    expect(items).toHaveLength(2);
    expect(within(items[0]).getByText("Steam")).toBeInTheDocument();
    expect(within(items[0]).getByText("Planned")).toBeInTheDocument();
    expect(within(items[1]).getByText("Unavailable")).toBeInTheDocument();
  });
});

describe("ProviderCatalog", () => {
  it("separates integrations from unavailable platforms", () => {
    render(<ProviderCatalog providers={[steam, retro, psn]} />);

    const integrations = screen.getByRole("region", { name: "Integrations" });
    expect(within(integrations).getByRole("heading", { name: "Steam" })).toBeInTheDocument();
    expect(within(integrations).queryByText("PlayStation Network")).not.toBeInTheDocument();

    const unavailable = screen.getByRole("region", { name: "Not available" });
    expect(within(unavailable).getByText("Sony offers no public trophy API.")).toBeInTheDocument();
  });

  it("describes linking without passwords and lists planned capabilities", () => {
    render(<ProviderCatalog providers={[steam]} />);
    expect(
      screen.getByText("Sign in through Steam. No password or key is shared with AchievementHub."),
    ).toBeInTheDocument();
    expect(screen.getByText("Will track")).toBeInTheDocument();
    expect(screen.getByText("Rarity")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Not available yet" })).toBeDisabled();
    expect(screen.getByRole("link", { name: /API docs/ })).toHaveAttribute(
      "href",
      "https://partner.steamgames.com/doc/webapi_overview",
    );
  });

  it("shows provider scores as separate metrics", () => {
    render(<ProviderCatalog providers={[retro]} />);
    const scores = screen.getByText("Scores (kept separate)").nextElementSibling as HTMLElement;
    expect(within(scores).getByText("Points")).toBeInTheDocument();
    expect(within(scores).getByText("RetroPoints")).toBeInTheDocument();
    expect(screen.getByText("Achievement points")).toBeInTheDocument();
  });
});

describe("instance setup", () => {
  it("names missing server settings without showing values", () => {
    render(
      <ProviderCatalog
        providers={[
          {
            ...steam,
            setup: {
              enabled: true,
              configured: false,
              missingSettings: ["STEAM_WEB_API_KEY"],
              linkable: false,
              linkMethod: "redirect",
              linkForm: [],
            },
          },
        ]}
      />,
    );
    expect(screen.getByText("This instance")).toBeInTheDocument();
    expect(screen.getByText("STEAM_WEB_API_KEY")).toBeInTheDocument();
  });

  it("says when the instance is ready or the provider is disabled", () => {
    render(
      <ProviderCatalog
        providers={[
          { ...steam, setup: { ...readySetup, linkable: false } },
          { ...retro, setup: { ...readySetup, enabled: false, linkable: false } },
        ]}
      />,
    );
    expect(
      screen.getByText("Ready: the required server settings are present."),
    ).toBeInTheDocument();
    expect(
      screen.getByText("Disabled by the administrator of this instance."),
    ).toBeInTheDocument();
  });

  it("shows nothing when the setup is unknown", () => {
    render(<ProviderCatalog providers={[steam]} />);
    expect(screen.queryByText("This instance")).not.toBeInTheDocument();
  });
});

describe("ProvidersUnavailable", () => {
  it("explains why the catalog is missing", () => {
    render(<ProvidersUnavailable reason="The API is not reachable." />);
    expect(screen.getByRole("status")).toHaveTextContent("The API is not reachable.");
  });
});

describe("linking", () => {
  const ready = {
    ...steam,
    status: "in_development" as const,
    setup: readySetup,
  };

  it("offers to link a provider the instance is ready for, as a preview while in development", async () => {
    const action = vi.fn(async (formData: FormData) => {
      expect(formData.get("provider")).toBe("steam");
    });
    render(<ProviderCatalog providers={[ready]} linkAction={action} />);
    expect(screen.getByText(/Linking and synchronization work/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: "Link Steam" }));
    expect(action).toHaveBeenCalledOnce();
  });

  it("does not offer linking without an action or when the instance is not ready", () => {
    render(<ProviderCatalog providers={[ready]} />);
    expect(screen.getByRole("button", { name: "Not available yet" })).toBeDisabled();
  });

  const byUsername = {
    ...retro,
    status: "in_development" as const,
    setup: {
      ...readySetup,
      linkMethod: "form" as const,
      linkForm: [
        {
          name: "username",
          label: "RetroAchievements username",
          description: "Your profile must be public.",
          secret: false,
          required: true,
        },
        {
          name: "api_key",
          label: "Your web API key",
          description: null,
          secret: true,
          required: false,
        },
      ],
    },
  };

  it("links a provider with its form, keys in a password input", async () => {
    const formAction = vi.fn(async (formData: FormData) => {
      expect(formData.get("provider")).toBe("retroachievements");
      expect(formData.get("value.username")).toBe("PixelPilgrim");
      expect(formData.get("value.api_key")).toBe("");
    });
    const redirectAction = vi.fn(async () => {});
    render(
      <ProviderCatalog
        providers={[byUsername]}
        linkAction={redirectAction}
        linkFormAction={formAction}
      />,
    );
    const form = screen.getByRole("form", { name: "Link RetroAchievements" });
    const username = within(form).getByLabelText("RetroAchievements username");
    expect(username).toBeRequired();
    expect(username).toHaveAccessibleDescription("Your profile must be public.");
    const key = within(form).getByLabelText(/Your web API key/);
    expect(key).toHaveAttribute("type", "password");
    expect(key).not.toBeRequired();
    expect(within(form).getByText("(optional)")).toBeInTheDocument();

    await userEvent.type(username, "PixelPilgrim");
    await userEvent.click(within(form).getByRole("button", { name: "Link RetroAchievements" }));
    expect(formAction).toHaveBeenCalledOnce();
    expect(redirectAction).not.toHaveBeenCalled();
  });

  it("shows no form when the provider cannot be linked", () => {
    render(
      <ProviderCatalog
        providers={[{ ...byUsername, setup: { ...byUsername.setup, linkable: false } }]}
        linkFormAction={vi.fn(async () => {})}
      />,
    );
    expect(screen.queryByRole("form")).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Not available yet" })).toBeDisabled();
  });
});
