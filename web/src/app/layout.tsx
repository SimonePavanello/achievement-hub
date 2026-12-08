import type { Metadata, Viewport } from "next";
import { IBM_Plex_Mono, Press_Start_2P, Space_Grotesk } from "next/font/google";

import { AppShell } from "@/components/app-shell";
import { PreferencesSync } from "@/components/preferences-sync";
import { TooltipProvider } from "@/components/ui/tooltip";
import { PREFERENCES_BOOT_SCRIPT } from "@/lib/preferences";

import "./globals.css";

const spaceGrotesk = Space_Grotesk({
  subsets: ["latin"],
  variable: "--font-space-grotesk",
  display: "swap",
});

const plexMono = IBM_Plex_Mono({
  subsets: ["latin"],
  weight: ["400", "500", "600"],
  variable: "--font-plex-mono",
  display: "swap",
});

const pressStart = Press_Start_2P({
  subsets: ["latin"],
  weight: "400",
  variable: "--font-press-start",
  display: "swap",
});

export const metadata: Metadata = {
  title: {
    default: "AchievementHub",
    template: "%s · AchievementHub",
  },
  description:
    "Insert Coin. Track Your Legacy. A self-hosted hub for achievements and trophies across gaming platforms.",
  applicationName: "AchievementHub",
};

export const viewport: Viewport = {
  colorScheme: "dark light",
  themeColor: "#0b0a1a",
};

export default function RootLayout({ children }: LayoutProps<"/">) {
  return (
    <html
      lang="en"
      className={`${spaceGrotesk.variable} ${plexMono.variable} ${pressStart.variable} dark`}
      data-theme="dark"
      data-crt="on"
      data-motion="system"
      suppressHydrationWarning
    >
      <head>
        {/* Applies stored theme, CRT and motion preferences before the first paint. */}
        <script dangerouslySetInnerHTML={{ __html: PREFERENCES_BOOT_SCRIPT }} />
      </head>
      <body>
        <TooltipProvider>
          <PreferencesSync />
          <AppShell>{children}</AppShell>
        </TooltipProvider>
        <div aria-hidden className="crt-overlay" />
      </body>
    </html>
  );
}
