# AchievementHub web UI

Next.js (App Router) frontend of AchievementHub. See the [root README](../README.md) for the
project overview and [`docs/DESIGN.md`](../docs/DESIGN.md) for the design system.

## Development

```sh
npm ci
npm run dev        # http://localhost:3000
```

The UI reads the API location from `API_INTERNAL_URL` (default `http://localhost:8080`) at request
time, on the server only.

## Scripts

| Script | Purpose |
|--------|---------|
| `npm run dev` | Development server |
| `npm run build` / `npm start` | Production build and server (`output: "standalone"`) |
| `npm run lint` | ESLint |
| `npm run typecheck` | Generate route types and run `tsc` |
| `npm test` | Vitest unit and component tests |

## Structure

```
src/
├── app/          routes: Overview, My Games, Achievements, Collections, Statistics,
│                 Connected Accounts, Settings
├── components/   app shell, arcade components, shadcn/ui primitives (components/ui)
└── lib/          API client, provider catalog, navigation, preferences
```

Cache Components is enabled: data that must be fresh on every request is read inside
`<Suspense>`, after `connection()` (see `components/system-status-card.tsx`).
