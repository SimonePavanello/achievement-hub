import { LogOut, ShieldCheck, UserRound } from "lucide-react";

import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import type { User } from "@/lib/api/auth";

export type BadgeState = { state: "signed-in"; user: User } | { state: "unknown"; reason: string };

/** Who is signed in, with a sign-out button. */
export function UserBadgeView({
  current,
  signOut,
}: {
  current: BadgeState;
  signOut: () => Promise<void>;
}) {
  if (current.state === "unknown") {
    return (
      <div className="space-y-1 rounded-lg border border-sidebar-border p-3" role="status">
        <p className="text-sm font-medium">Account unavailable</p>
        <p className="text-xs text-muted-foreground">{current.reason}</p>
      </div>
    );
  }

  const { user } = current;
  const admin = user.role === "admin";
  const RoleIcon = admin ? ShieldCheck : UserRound;
  return (
    <div className="flex items-center gap-3 rounded-lg border border-sidebar-border p-3">
      <span
        aria-hidden
        className="grid size-9 shrink-0 place-items-center rounded-md bg-neon-purple/15 text-neon-purple"
      >
        <RoleIcon className="size-4" />
      </span>
      <div className="min-w-0 flex-1">
        <p className="truncate text-sm font-medium" title={user.email}>
          {user.displayName}
        </p>
        <p className="text-xs text-muted-foreground">{admin ? "Administrator" : "Member"}</p>
      </div>
      <form action={signOut}>
        <Button type="submit" variant="ghost" size="icon" aria-label="Sign out" title="Sign out">
          <LogOut aria-hidden />
        </Button>
      </form>
    </div>
  );
}

export function UserBadgeSkeleton() {
  return (
    <div className="flex items-center gap-3 rounded-lg border border-sidebar-border p-3">
      <Skeleton className="size-9 rounded-md" />
      <div className="flex-1 space-y-2">
        <Skeleton className="h-3 w-24" />
        <Skeleton className="h-3 w-16" />
      </div>
    </div>
  );
}
