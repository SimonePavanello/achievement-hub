import { ExternalLink, UserRound } from "lucide-react";

import { UnlinkButton } from "@/components/unlink-button";
import type { GamingAccount } from "@/lib/api/accounts";
import { providerColor, providerName } from "@/lib/providers";

const DATE = new Intl.DateTimeFormat("en", { dateStyle: "medium", timeZone: "UTC" });

function formatDate(value: string): string {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? value : DATE.format(date);
}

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
  return (
    <p className="text-xs text-muted-foreground">
      {account.lastSyncedAt
        ? `Last synchronized ${formatDate(account.lastSyncedAt)}.`
        : "Not synchronized yet: synchronization arrives in the next update."}
    </p>
  );
}

/** The signed-in user's linked gaming accounts. */
export function LinkedAccountList({
  accounts,
  unlinkAction,
}: {
  accounts: GamingAccount[];
  unlinkAction: (formData: FormData) => Promise<void>;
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
                <UnlinkButton accountId={account.id} label={`${provider} ${name}`} action={unlinkAction} />
              </div>
            </div>
          </li>
        );
      })}
    </ul>
  );
}
