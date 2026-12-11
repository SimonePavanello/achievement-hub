import { Suspense } from "react";

import { AppShell } from "@/components/app-shell";
import { UserBadge } from "@/components/user-badge";
import { UserBadgeSkeleton } from "@/components/user-badge-view";

/** Pages for signed-in users. `proxy.ts` sends visitors without a session to `/login`. */
export default function AppLayout({ children }: LayoutProps<"/">) {
  return (
    <AppShell
      user={
        <Suspense fallback={<UserBadgeSkeleton />}>
          <UserBadge />
        </Suspense>
      }
    >
      {children}
    </AppShell>
  );
}
