"use client";

import { useSyncExternalStore } from "react";

import {
  DEFAULT_PREFERENCES,
  PREFERENCES_STORAGE_KEY,
  type Preferences,
  applyPreferences,
  parsePreferences,
} from "@/lib/preferences";

const listeners = new Set<() => void>();
let current: Preferences | null = null;

function readStorage(): string | null {
  try {
    return window.localStorage.getItem(PREFERENCES_STORAGE_KEY);
  } catch {
    return null;
  }
}

function writeStorage(value: Preferences): void {
  try {
    window.localStorage.setItem(PREFERENCES_STORAGE_KEY, JSON.stringify(value));
  } catch {
    // Storage unavailable: the preference still applies for this page view.
  }
}

function systemPrefersLight(): boolean {
  return window.matchMedia?.("(prefers-color-scheme: light)").matches ?? false;
}

function snapshot(): Preferences {
  if (current === null) current = parsePreferences(readStorage());
  return current;
}

function emit(): void {
  for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);

  const onStorage = (event: StorageEvent) => {
    if (event.key !== PREFERENCES_STORAGE_KEY) return;
    current = parsePreferences(event.newValue);
    applyPreferences(document.documentElement, current, systemPrefersLight());
    emit();
  };
  window.addEventListener("storage", onStorage);

  return () => {
    listeners.delete(listener);
    window.removeEventListener("storage", onStorage);
  };
}

/** Updates preferences, persists them when possible and applies them to the document. */
export function updatePreferences(patch: Partial<Preferences>): void {
  current = { ...snapshot(), ...patch };
  writeStorage(current);
  applyPreferences(document.documentElement, current, systemPrefersLight());
  emit();
}

/** Current preferences. Renders the defaults on the server and during hydration. */
export function usePreferences(): Preferences {
  return useSyncExternalStore(subscribe, snapshot, () => DEFAULT_PREFERENCES);
}

/** Re-applies the theme when the OS colour scheme changes and the user chose `system`. */
export function watchSystemTheme(): () => void {
  const query = window.matchMedia?.("(prefers-color-scheme: light)");
  if (!query) return () => {};
  const onChange = () => {
    applyPreferences(document.documentElement, snapshot(), query.matches);
  };
  query.addEventListener("change", onChange);
  return () => query.removeEventListener("change", onChange);
}
