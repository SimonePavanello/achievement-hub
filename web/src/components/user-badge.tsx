import { redirect } from "next/navigation";
import { connection } from "next/server";

import { signOutAction } from "@/app/actions/auth";
import { UserBadgeView } from "@/components/user-badge-view";
import { currentUser } from "@/lib/session";

/**
 * The signed-in user, read at request time: render it inside a `<Suspense>` boundary. A session
 * the API rejects ends at `/auth/expired`, which clears the cookie.
 */
export async function UserBadge() {
  await connection();
  const current = await currentUser();
  if (current.state === "signed-out") redirect("/auth/expired");
  return <UserBadgeView current={current} signOut={signOutAction} />;
}
