"use client";

import { Menu, X } from "lucide-react";
import Link from "next/link";
import { usePathname } from "next/navigation";
import { Suspense, useState, type ReactNode } from "react";
import { cn } from "cn";

import { PixelCoin } from "@/components/pixel-art";
import { Button } from "@/components/ui/button";
import { NAV_ITEMS, isActive } from "@/lib/navigation";

export function Brand() {
  return (
    <Link href="/" className="flex items-center gap-3 rounded-md">
      <PixelCoin className="size-9 shrink-0" />
      <span className="flex flex-col">
        <span className="arcade-label text-[0.6rem] text-foreground text-glow">
          Achievement<span className="text-neon-yellow">Hub</span>
        </span>
        <span className="text-xs text-muted-foreground">Insert Coin. Track Your Legacy.</span>
      </span>
    </Link>
  );
}

/** The menu with the current section highlighted. The address is read at request time, so it
 *  renders inside `<Suspense>`; the fallback is the same menu without a highlight. */
function Navigation({ onNavigate }: { onNavigate?: () => void }) {
  return (
    <Suspense fallback={<NavLinks pathname="" onNavigate={onNavigate} />}>
      <CurrentNavLinks onNavigate={onNavigate} />
    </Suspense>
  );
}

function CurrentNavLinks({ onNavigate }: { onNavigate?: () => void }) {
  return <NavLinks pathname={usePathname()} onNavigate={onNavigate} />;
}

function NavLinks({ pathname, onNavigate }: { pathname: string; onNavigate?: () => void }) {
  return (
    <ul className="flex flex-col gap-1">
      {NAV_ITEMS.map(({ href, label, icon: Icon }) => {
        const active = isActive(href, pathname);
        return (
          <li key={href}>
            <Link
              href={href}
              onClick={onNavigate}
              aria-current={active ? "page" : undefined}
              className={cn(
                "flex items-center gap-3 rounded-md border border-transparent px-3 py-2 text-sm transition-colors",
                "hover:bg-sidebar-accent hover:text-sidebar-accent-foreground",
                active &&
                  "border-neon-purple/40 bg-sidebar-accent text-sidebar-accent-foreground shadow-[inset_3px_0_0_var(--neon-purple)]",
              )}
            >
              <Icon
                aria-hidden
                className={cn("size-4", active ? "text-neon-purple" : "text-muted-foreground")}
              />
              {label}
            </Link>
          </li>
        );
      })}
    </ul>
  );
}

function SidebarFooter() {
  return (
    <div className="space-y-1 border-t border-sidebar-border px-2 pt-4">
      <p className="arcade-label animate-coin-blink text-neon-yellow">Insert coin</p>
      <p className="text-xs text-muted-foreground">Milestone 4 · RetroAchievements</p>
    </div>
  );
}

interface AppShellProps {
  children: ReactNode;
  /** The signed-in user, shown in the sidebar and the mobile menu. */
  user?: ReactNode;
}

/** Responsive application frame: fixed sidebar on desktop, collapsible menu on mobile. */
export function AppShell({ children, user }: AppShellProps) {
  const [menuOpen, setMenuOpen] = useState(false);

  return (
    <div className="flex min-h-dvh flex-col md:flex-row">
      <a
        href="#main"
        className="sr-only z-50 rounded-md bg-primary px-3 py-2 text-primary-foreground focus:not-sr-only focus:fixed focus:top-3 focus:left-3"
      >
        Skip to content
      </a>

      {/* Desktop sidebar */}
      <aside className="hidden w-64 shrink-0 flex-col gap-6 border-r border-sidebar-border bg-sidebar p-4 md:sticky md:top-0 md:flex md:h-dvh">
        <div className="arcade-marquee rounded-lg border border-sidebar-border p-3">
          <Brand />
        </div>
        <nav aria-label="Main" className="flex-1">
          <Navigation />
        </nav>
        {user}
        <SidebarFooter />
      </aside>

      {/* Mobile header */}
      <header className="sticky top-0 z-40 border-b border-sidebar-border bg-sidebar/95 backdrop-blur md:hidden">
        <div className="flex items-center justify-between gap-3 px-4 py-3">
          <Brand />
          <Button
            variant="ghost"
            size="icon"
            aria-expanded={menuOpen}
            aria-controls="mobile-nav"
            aria-label={menuOpen ? "Close menu" : "Open menu"}
            onClick={() => setMenuOpen((open) => !open)}
          >
            {menuOpen ? <X aria-hidden /> : <Menu aria-hidden />}
          </Button>
        </div>
        {menuOpen ? (
          <nav id="mobile-nav" aria-label="Main" className="border-t border-sidebar-border px-4 py-3">
            <Navigation onNavigate={() => setMenuOpen(false)} />
            {user ? <div className="mt-3">{user}</div> : null}
          </nav>
        ) : null}
      </header>

      <main id="main" className="min-w-0 flex-1 px-4 py-6 sm:px-6 lg:px-10 lg:py-10">
        <div className="mx-auto w-full max-w-6xl animate-rise-in">{children}</div>
      </main>
    </div>
  );
}
