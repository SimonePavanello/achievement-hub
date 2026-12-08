/**
 * Per-browser UI preferences (theme, CRT effect, reduced motion).
 *
 * These are viewer conveniences, so they live in localStorage. Every access is guarded because
 * storage can be unavailable (private mode, blocked site data); the UI then falls back to the
 * defaults and keeps working.
 */

export type ThemePreference = "dark" | "light" | "system";

export interface Preferences {
  theme: ThemePreference;
  crt: boolean;
  reducedMotion: boolean;
}

export const PREFERENCES_STORAGE_KEY = "ah:preferences";

export const DEFAULT_PREFERENCES: Preferences = Object.freeze({
  theme: "dark",
  crt: true,
  reducedMotion: false,
});

const THEMES: readonly ThemePreference[] = ["dark", "light", "system"];

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/** Parses stored preferences, falling back to the default for every invalid or missing field. */
export function parsePreferences(raw: string | null | undefined): Preferences {
  if (!raw) return DEFAULT_PREFERENCES;

  let data: unknown;
  try {
    data = JSON.parse(raw);
  } catch {
    return DEFAULT_PREFERENCES;
  }
  if (!isRecord(data)) return DEFAULT_PREFERENCES;

  return {
    theme: THEMES.includes(data.theme as ThemePreference)
      ? (data.theme as ThemePreference)
      : DEFAULT_PREFERENCES.theme,
    crt: typeof data.crt === "boolean" ? data.crt : DEFAULT_PREFERENCES.crt,
    reducedMotion:
      typeof data.reducedMotion === "boolean"
        ? data.reducedMotion
        : DEFAULT_PREFERENCES.reducedMotion,
  };
}

/** Resolves `system` to the concrete theme the OS asks for. */
export function resolveTheme(
  theme: ThemePreference,
  systemPrefersLight: boolean,
): "dark" | "light" {
  if (theme === "system") return systemPrefersLight ? "light" : "dark";
  return theme;
}

/** Applies preferences to the document root through a class and data attributes. */
export function applyPreferences(
  root: HTMLElement,
  preferences: Preferences,
  systemPrefersLight: boolean,
): void {
  const theme = resolveTheme(preferences.theme, systemPrefersLight);
  root.classList.toggle("dark", theme === "dark");
  root.dataset.theme = theme;
  root.dataset.crt = preferences.crt ? "on" : "off";
  root.dataset.motion = preferences.reducedMotion ? "reduced" : "system";
}

/**
 * Inline script that applies stored preferences before the first paint, so the page does not
 * flash the wrong theme. It must stay self-contained (no imports) because it is serialized.
 */
export const PREFERENCES_BOOT_SCRIPT = `(() => {
  const root = document.documentElement;
  try {
    const stored = JSON.parse(localStorage.getItem(${JSON.stringify(PREFERENCES_STORAGE_KEY)}) || "{}");
    let theme = ["dark", "light", "system"].includes(stored.theme) ? stored.theme : "dark";
    if (theme === "system") {
      theme = window.matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark";
    }
    root.classList.toggle("dark", theme === "dark");
    root.dataset.theme = theme;
    root.dataset.crt = stored.crt === false ? "off" : "on";
    root.dataset.motion = stored.reducedMotion === true ? "reduced" : "system";
  } catch {
    root.classList.add("dark");
  }
})();`;
