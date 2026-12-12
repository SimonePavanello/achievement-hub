import { ExternalLink, RefreshCw, UserRound } from "lucide-react";
import type { ReactNode } from "react";

import { UnlinkButton } from "@/components/unlink-button";
import { Button } from "@/components/ui/button";
import type { GamingAccount, SyncRun } from "@/lib/api/accounts";
import { providerColor, providerName } from "@/lib/providers";

const DATE = new Intl.DateTimeFormat("en", { dateStyle: "medium", timeZone: "UTC" });

function formatDate(value: string): string {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? value : DATE.format(date);
}

const DATE_TIME = new Intl.DateTimeFormat("en", {
  dateStyle: "medium",
  timeStyle: "short",
  timeZone: "UTC",
});
const RELATIVE = new Intl.RelativeTimeFormat("en", { numeric: "auto" });

/** "5 minutes ago", "in 2 hours": relative to `now`, with the exact UTC time kept for a title. */
export function relativeTime(value: string, now: number = Date.now()): string {
  const time = new Date(value).getTime();
  if (Number.isNaN(time)) return value;
  const seconds = Math.round((time - now) / 1000);
  const units: [Intl.RelativeTimeFormatUnit, number][] = [
    ["day", 86_400],
    ["hour", 3_600],
    ["minute", 60],
  ];
  for (const [unit, size] of units) {
    if (Math.abs(seconds) >= size) return RELATIVE.format(Math.trunc(seconds / size), unit);
  }
  return RELATIVE.format(0, "minute");
}

function exact(value: string): string {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? value : `${DATE_TIME.format(date)} UTC`;
}

function plural(count: number, word: string): string {
  return `${count} ${word}${count === 1 ? "" : "s"}`;
}

function runSummary(run: SyncRun): string {
  const counts = `${plural(run.gamesSynced, "game")} updated, ${plural(run.unlocksRecorded, "unlock")} recorded`;
  switch (run.status) {
    case "succeeded":
      return `Synchronized: ${counts}.`;
    case "partial":
      return `Partly synchronized: ${counts}. ${run.errorMessage ?? ""}`.trim();
    case "failed":
      return `Synchronization failed: ${run.errorMessage ?? "unknown error"}.`;
    case "cancelled":
      return "Synchronization cancelled.";
    case "running":
      return "Synchronizing now…";
  }
}

/** The account's synchronization state, without inventing anything. */
function SyncLine({ account }: { account: GamingAccount }) {
  if (account.status === "needs_attention") {
    return (
      <p className="text-xs text-destructive">
        Needs attention: link the account again, or check its privacy settings.
      </p>
    );
  }
  if (account.status === "disabled") {
    return <p className="text-xs text-muted-foreground">Synchronization paused.</p>;
  }
  const job = account.sync?.job;
  const run = account.sync?.lastRun;
  const lines: ReactNode[] = [];
  if (job?.status === "running") {
    lines.push(<span key="job">Synchronizing now… this page updates by itself.</span>);
  } else if (job && job.attempts > 0) {
    lines.push(
      <span key="job" title={exact(job.runAfter)}>
        Waiting to retry {relativeTime(job.runAfter)}
        {job.lastError ? `: ${job.lastError}` : "."}
      </span>,
    );
  } else if (job) {
    lines.push(<span key="job">Queued for synchronization.</span>);
  }
  if (run && run.status !== "running") {
    const when = run.finishedAt ?? run.startedAt;
    lines.push(
      <span key="run" className={run.status === "failed" ? "text-destructive" : undefined}>
        <span title={exact(when)}>{relativeTime(when)}</span>: {runSummary(run)}
      </span>,
    );
  } else if (!job && !run) {
    lines.push(
      <span key="none">
        {account.lastSyncedAt
          ? `Last synchronized ${relativeTime(account.lastSyncedAt)}.`
          : "Not synchronized yet."}
      </span>,
    );
  }
  return <p className="flex flex-col gap-0.5 text-xs text-muted-foreground">{lines}</p>;
}

function SyncButton({
  account,
  action,
}: {
  account: GamingAccount;
  action: (formData: FormData) => Promise<void>;
}) {
  if (account.status !== "active") return null;
  const busy = account.sync?.job?.status === "running";
  return (
    <form action={action}>
      <input type="hidden" name="account" value={account.id} />
      <Button type="submit" variant="ghost" size="sm" disabled={busy}>
        <RefreshCw aria-hidden className={busy ? "animate-spin" : undefined} />
        {busy ? "Syncing…" : "Sync now"}
      </Button>
    </form>
  );
}

/** The signed-in user's linked gaming accounts. */
export function LinkedAccountList({
  accounts,
  unlinkAction,
  syncAction,
}: {
  accounts: GamingAccount[];
  unlinkAction: (formData: FormData) => Promise<void>;
  syncAction: (formData: FormData) => Promise<void>;
}) {
  if (accounts.length === 0) {
    return (
      <p className="arcade-panel p-5 text-sm text-muted-foreground">
        No gaming account is linked yet. Link one from the integrations below.
      </p>
    );
  }
  return (
    <ul className="grid gap-4 md:grid-cols-2">
      {accounts.map((account) => {
        const name = account.displayName ?? account.externalId;
        const provider = providerName(account.provider);
        return (
          <li
            key={account.id}
            className="arcade-panel flex flex-col gap-3 border-l-4 p-4"
            style={{ borderLeftColor: providerColor(account.provider) }}
          >
            <div className="flex items-center gap-3">
              {account.avatarUrl ? (
                // Provider avatars are shown as they are, from the provider's own CDN.
                // eslint-disable-next-line @next/next/no-img-element
                <img
                  src={account.avatarUrl}
                  alt=""
                  width={48}
                  height={48}
                  referrerPolicy="no-referrer"
                  className="size-12 rounded-md"
                />
              ) : (
                <span aria-hidden className="grid size-12 place-items-center rounded-md bg-muted">
                  <UserRound className="size-5 text-muted-foreground" />
                </span>
              )}
              <div className="min-w-0 flex-1">
                <p className="truncate font-medium">{name}</p>
                <p className="text-xs text-muted-foreground">
                  {provider} · <span className="font-mono">{account.externalId}</span>
                </p>
              </div>
            </div>
            <SyncLine account={account} />
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="text-xs text-muted-foreground">
                Linked {formatDate(account.linkedAt)}
                {account.ownership === "verified" ? ", verified by signing in" : ""}
              </span>
              <div className="flex items-center gap-1">
                {account.profileUrl ? (
                  <a
                    href={account.profileUrl}
                    target="_blank"
                    rel="noreferrer noopener"
                    className="inline-flex items-center gap-1 rounded-md px-2 py-1 text-xs hover:bg-muted"
                  >
                    Profile
                    <ExternalLink aria-hidden className="size-3" />
                  </a>
                ) : null}
                <SyncButton account={account} action={syncAction} />
                <UnlinkButton accountId={account.id} label={`${provider} ${name}`} action={unlinkAction} />
              </div>
            </div>
          </li>
        );
      })}
    </ul>
  );
}
