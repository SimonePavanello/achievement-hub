# Design System: "Insert Coin"

**AchievementHub: Insert Coin. Track Your Legacy.**

The visual identity mixes 1990s arcade aesthetics with the usability of a modern SaaS dashboard.
The arcade elements are flavour. Readability, contrast and accessibility come first.

## Principles

1. **Arcade accents, dashboard clarity.** Neon is for emphasis (active states, key numbers,
   focus), never for large surfaces or body text.
2. **Pixel art in small doses.** Logo mark, badges, medals and decorative dividers. Body text,
   icons in dense UI and charts stay crisp and vector.
3. **Motion is optional.** Animations are short and subtle. They are off when the OS asks for
   reduced motion or when the user turns them off in Settings.
4. **CRT is optional.** Scanlines are a light overlay (`pointer-events: none`) that users can
   turn off.
5. **Honest UI.** Empty states explain what will appear and why. Metrics appear only when the
   provider supports them.

## Typography

| Role | Font | Usage |
|------|------|-------|
| Arcade display | Press Start 2P | Short, small uppercase headings, labels, badges. Never paragraphs. |
| Interface | Space Grotesk | All UI text, body copy, navigation |
| Data | IBM Plex Mono | Statistics, counters, percentages, timestamps, IDs |

Fonts are self-hosted at build time through `next/font`, so there are no runtime requests to
Google.

## Colour tokens (dark theme, default)

| Token | Value | Use |
|-------|-------|-----|
| `--background` | `#0b0a1a` | App background |
| `--card` | `#151331` | Cards and panels |
| `--border` | `#2d2a5a` | Hairlines |
| `--foreground` | `#ecebff` | Primary text (contrast above 15:1 on background) |
| `--muted-foreground` | `#a9a6d1` | Secondary text (contrast above 7:1 on background) |
| `--neon-purple` / `--primary` | `#b37bff` | Primary actions, active navigation |
| `--neon-cyan` | `#34e1f5` | Links, focus rings, information |
| `--neon-magenta` | `#ff5ccf` | Highlights, rare achievements |
| `--neon-yellow` | `#ffd23f` | Coins, gold, "insert coin" accents |

A light theme mirrors these tokens with darker accents for AA contrast.

## Provider identity

Each provider has an identity colour and a text label used for badges, chart series and section
accents. Official logos are not shipped. A provider's colour is never the only signal: labels or
icons always come with it.

| Provider | Token | Colour |
|----------|-------|--------|
| Steam | `--provider-steam` | `#66c0f4` |
| RetroAchievements | `--provider-retroachievements` | `#ffcc4d` |
| PlayStation | `--provider-playstation` | `#4d8dff` |
| Xbox | `--provider-xbox` | `#5fd068` |

## Components

* **Sidebar**: the arcade-cabinet marquee with the logo, navigation, and a "credits" area showing
  connected accounts.
* **Cards**: dark panels with a 1px border and a subtle inner glow on hover or focus.
* **Medal cards** _(M5)_: achievements as collectible arcade medals (locked, unlocked, secret).
* **Game select** _(M5)_: a game grid inspired by arcade selection screens, with keyboard
  navigation.
* **Unlock toast** _(M5)_: a short "ACHIEVEMENT UNLOCKED" animation, replaced by a static toast
  under reduced motion.

## Accessibility checklist

* Text contrast is at least 4.5:1 (body) and 3:1 (large text and UI components).
* Focus is always visible (cyan ring). Every interactive element works from the keyboard.
* `prefers-reduced-motion` and an in-app "reduce motion" switch.
* A "CRT effect" switch. CRT is decorative and never needed to read content.
* Status is never conveyed by colour alone.
* Semantic landmarks (`nav`, `main`, headings in order) and a skip-to-content link.
