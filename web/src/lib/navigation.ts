import {
  ChartColumn,
  Gamepad2,
  Layers,
  LayoutDashboard,
  Link2,
  Settings,
  Trophy,
  type LucideIcon,
} from "lucide-react";

export interface NavItem {
  href: string;
  label: string;
  icon: LucideIcon;
}

export const NAV_ITEMS: readonly NavItem[] = [
  { href: "/", label: "Overview", icon: LayoutDashboard },
  { href: "/games", label: "My Games", icon: Gamepad2 },
  { href: "/achievements", label: "Achievements", icon: Trophy },
  { href: "/collections", label: "Collections", icon: Layers },
  { href: "/statistics", label: "Statistics", icon: ChartColumn },
  { href: "/accounts", label: "Connected Accounts", icon: Link2 },
  { href: "/settings", label: "Settings", icon: Settings },
];

/** `true` when `pathname` belongs to the section of `href`. */
export function isActive(href: string, pathname: string): boolean {
  if (href === "/") return pathname === "/";
  return pathname === href || pathname.startsWith(`${href}/`);
}
