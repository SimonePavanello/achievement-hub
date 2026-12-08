"use client";

import { useEffect } from "react";

import { watchSystemTheme } from "@/lib/preferences-store";

/** Keeps the `system` theme in sync with OS colour-scheme changes. Renders nothing. */
export function PreferencesSync() {
  useEffect(() => watchSystemTheme(), []);
  return null;
}
