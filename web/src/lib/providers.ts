/**
 * Provider catalog shown in the UI.
 *
 * Status values mirror docs/PROVIDER_INTEGRATION.md. A provider may only be marked `available`
 * once its adapter is implemented and verified against the live API. From Milestone 2 the API's
 * provider registry becomes the source of truth and this file keeps only visual identity.
 */

export type IntegrationStatus =
  | "available"
  | "in_development"
  | "planned"
  | "unavailable";

export type ProviderMetric =
  | "games"
  | "achievements"
  | "completion"
  | "hardcore"
  | "points"
  | "retropoints"
  | "trophy_grades"
  | "gamerscore";

export interface ProviderInfo {
  id: string;
  name: string;
  status: IntegrationStatus;
  /** CSS colour of the provider identity, e.g. `var(--provider-steam)`. */
  color: string;
  /** How a user links an account, in plain words. */
  linking: string;
  /** Metrics this provider can supply once integrated; the UI shows nothing else. */
  metrics: readonly ProviderMetric[];
  /** Why the status is what it is. */
  note: string;
  milestone?: string;
}

export const STATUS_LABELS: Record<IntegrationStatus, string> = {
  available: "Available",
  in_development: "In development",
  planned: "Planned",
  unavailable: "Unavailable",
};

export const PROVIDERS: readonly ProviderInfo[] = [
  {
    id: "steam",
    name: "Steam",
    status: "planned",
    color: "var(--provider-steam)",
    linking: "Sign in through Steam (OpenID). No password or key is shared with AchievementHub.",
    metrics: ["games", "achievements", "completion"],
    note: "Official Steam Web API. Requires public game details on the Steam profile.",
    milestone: "Milestone 3",
  },
  {
    id: "retroachievements",
    name: "RetroAchievements",
    status: "planned",
    color: "var(--provider-retroachievements)",
    linking: "Enter your RetroAchievements username (public profile).",
    metrics: ["games", "achievements", "completion", "hardcore", "points", "retropoints"],
    note: "Official RetroAchievements Web API, including hardcore unlocks.",
    milestone: "Milestone 4",
  },
  {
    id: "playstation",
    name: "PlayStation Network",
    status: "unavailable",
    color: "var(--provider-playstation)",
    linking: "Not possible today.",
    metrics: ["games", "achievements", "completion", "trophy_grades"],
    note:
      "Sony offers no public trophy API. Community tools need a browser session token, which AchievementHub will not collect.",
    milestone: "Re-evaluated in Milestone 7",
  },
  {
    id: "xbox",
    name: "Xbox Network",
    status: "unavailable",
    color: "var(--provider-xbox)",
    linking: "Not possible today.",
    metrics: ["games", "achievements", "completion", "gamerscore"],
    note:
      "Microsoft documents its sign-in flow for Xbox title websites. Whether a third-party app may use it is unconfirmed.",
    milestone: "Feasibility review in Milestone 7",
  },
] as const;

export const METRIC_LABELS: Record<ProviderMetric, string> = {
  games: "Games",
  achievements: "Achievements",
  completion: "Completion",
  hardcore: "Hardcore unlocks",
  points: "Points",
  retropoints: "RetroPoints",
  trophy_grades: "Trophy grades",
  gamerscore: "Gamerscore",
};
