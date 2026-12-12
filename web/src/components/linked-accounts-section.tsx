import "server-only";

import { redirect } from "next/navigation";
import { connection } from "next/server";

import { syncAccountAction, unlinkAccountAction } from "@/app/actions/accounts";
import { AutoRefresh } from "@/components/auto-refresh";
import { LinkedAccountList } from "@/components/linked-accounts";
import { fetchLinkedAccounts } from "@/lib/api/accounts";
import { apiBaseUrl } from "@/lib/api/base-url";
import { sessionToken } from "@/lib/session";

/** The signed-in user's gaming accounts, read at request time: render inside `<Suspense>`. */
export async function LinkedAccountsSection() {
  await connection();
  const token = await sessionToken();
  if (!token) redirect("/auth/expired");
  const result = await fetchLinkedAccounts(apiBaseUrl(), token);
  if (result.ok) {
    const active = result.value.some((account) => account.sync?.job != null);
    return (
      <>
        <AutoRefresh active={active} />
        <LinkedAccountList
          accounts={result.value}
          unlinkAction={unlinkAccountAction}
          syncAction={syncAccountAction}
        />
      </>
    );
  }
  if (result.kind === "unauthenticated") redirect("/auth/expired");
  const reason =
    result.kind === "problem" ? (result.problem.detail ?? result.problem.title) : result.reason;
  return (
    <p role="status" className="rounded-lg border border-dashed p-4 text-sm text-muted-foreground">
      Your accounts could not be loaded. {reason}
    </p>
  );
}
