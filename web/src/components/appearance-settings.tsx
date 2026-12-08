"use client";

import { Label } from "@/components/ui/label";
import { RadioGroup, RadioGroupItem } from "@/components/ui/radio-group";
import { Switch } from "@/components/ui/switch";
import type { ThemePreference } from "@/lib/preferences";
import { updatePreferences, usePreferences } from "@/lib/preferences-store";

const THEME_OPTIONS: { value: ThemePreference; label: string; hint: string }[] = [
  { value: "dark", label: "Arcade (dark)", hint: "The default cabinet look." },
  { value: "light", label: "Daylight (light)", hint: "High-contrast light surfaces." },
  { value: "system", label: "System", hint: "Follow your operating system." },
];

function isThemePreference(value: string): value is ThemePreference {
  return THEME_OPTIONS.some((option) => option.value === value);
}

/** Per-browser appearance preferences. Stored locally; nothing is sent to the server. */
export function AppearanceSettings() {
  const preferences = usePreferences();

  return (
    <div className="space-y-8">
      <fieldset className="space-y-3">
        <legend className="mb-3 text-sm font-medium">Theme</legend>
        <RadioGroup
          value={preferences.theme}
          onValueChange={(value) => {
            if (isThemePreference(value)) updatePreferences({ theme: value });
          }}
          className="grid gap-3 sm:grid-cols-3"
        >
          {THEME_OPTIONS.map((option) => (
            <Label
              key={option.value}
              htmlFor={`theme-${option.value}`}
              className="arcade-panel flex cursor-pointer items-start gap-3 p-4 font-normal has-[[data-state=checked]]:border-neon-purple"
            >
              <RadioGroupItem id={`theme-${option.value}`} value={option.value} className="mt-0.5" />
              <span className="flex flex-col gap-1">
                <span className="text-sm font-medium">{option.label}</span>
                <span className="text-xs text-muted-foreground">{option.hint}</span>
              </span>
            </Label>
          ))}
        </RadioGroup>
      </fieldset>

      <div className="flex items-start justify-between gap-6">
        <div className="space-y-1">
          <Label htmlFor="crt-effect" className="text-sm font-medium">
            CRT effect
          </Label>
          <p id="crt-effect-hint" className="text-xs text-muted-foreground">
            Subtle scanlines over the dark theme. Purely decorative.
          </p>
        </div>
        <Switch
          id="crt-effect"
          aria-describedby="crt-effect-hint"
          checked={preferences.crt}
          onCheckedChange={(checked) => updatePreferences({ crt: checked })}
        />
      </div>

      <div className="flex items-start justify-between gap-6">
        <div className="space-y-1">
          <Label htmlFor="reduce-motion" className="text-sm font-medium">
            Reduce motion
          </Label>
          <p id="reduce-motion-hint" className="text-xs text-muted-foreground">
            Turns off animations. Your operating system setting is always respected too.
          </p>
        </div>
        <Switch
          id="reduce-motion"
          aria-describedby="reduce-motion-hint"
          checked={preferences.reducedMotion}
          onCheckedChange={(checked) => updatePreferences({ reducedMotion: checked })}
        />
      </div>
    </div>
  );
}
