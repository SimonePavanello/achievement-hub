/**
 * Visual identity and wording for providers. The catalog itself (status, capabilities,
 * metrics) comes from the API: see `lib/api/providers.ts`.
 */

import type { AuthMethod, Capability, IntegrationStatus } from "@/lib/api/providers";

export const STATUS_LABELS: Record<IntegrationStatus, string> = {
  available: "Available",
  in_development: "In development",
  planned: "Planned",
  unavailable: "Unavailable",
};

export const CAPABILITY_LABELS: Record<Capability, string> = {
  profile: "Profile",
  library: "Library",
  playtime: "Playtime",
  achievement_schema: "Achievements",
  achievement_progress: "Unlocks",
  unlock_timestamps: "Unlock dates",
  hidden_achievements: "Secret achievements",
  global_rarity: "Rarity",
  achievement_points: "Achievement points",
  trophy_grades: "Trophy grades",
  hardcore_mode: "Hardcore",
  completion_awards: "Completion awards",
  recent_unlocks: "Incremental sync",
};

const PROVIDER_COLORS: Record<string, string> = {
  steam: "var(--provider-steam)",
  retroachievements: "var(--provider-retroachievements)",
  playstation: "var(--provider-playstation)",
  xbox: "var(--provider-xbox)",
};

const PROVIDER_NAMES: Record<string, string> = {
  steam: "Steam",
  retroachievements: "RetroAchievements",
  playstation: "PlayStation Network",
  xbox: "Xbox Network",
};

/** Display name of a provider ID, or the ID itself. */
export function providerName(id: string): string {
  return PROVIDER_NAMES[id] ?? id;
}

/** Identity colour of a provider; a neutral colour for providers without one. */
export function providerColor(id: string): string {
  return PROVIDER_COLORS[id] ?? "var(--provider-other)";
}

/** How a user links an account, in plain words. Gaming passwords are never requested. */
export function linkingText(providerName: string, method: AuthMethod): string {
  switch (method) {
    case "openid2":
      return `Sign in through ${providerName}. No password or key is shared with AchievementHub.`;
    case "oauth2":
      return `Authorize AchievementHub with your ${providerName} account. Your password is never shared.`;
    case "api_key":
      return `Provide an API key issued by ${providerName}. It is stored encrypted.`;
    case "public_profile":
      return `Enter your public ${providerName} username. Only public data is read.`;
  }
}
