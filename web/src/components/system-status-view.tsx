import { CircleAlert, CircleCheck, CircleDashed, Database, Server } from "lucide-react";
import type { ReactNode } from "react";

import { Skeleton } from "@/components/ui/skeleton";
import type { SystemStatus } from "@/lib/api/system-status";

type RowState = "up" | "down" | "unknown";

const ROW_STYLES: Record<RowState, { label: string; className: string; icon: ReactNode }> = {
  up: {
    label: "Online",
    className: "text-success",
    icon: <CircleCheck aria-hidden className="size-4" />,
  },
  down: {
    label: "Offline",
    className: "text-destructive",
    icon: <CircleAlert aria-hidden className="size-4" />,
  },
  unknown: {
    label: "Unknown",
    className: "text-muted-foreground",
    icon: <CircleDashed aria-hidden className="size-4" />,
  },
};

function StatusRow({
  icon,
  name,
  state,
  detail,
}: {
  icon: ReactNode;
  name: string;
  state: RowState;
  detail?: string;
}) {
  const style = ROW_STYLES[state];
  return (
    <li className="flex items-start justify-between gap-4 py-2">
      <span className="flex items-center gap-2 text-sm">
        {icon}
        {name}
      </span>
      <span className="flex flex-col items-end text-right">
        <span className={`flex items-center gap-1.5 font-mono text-sm ${style.className}`}>
          {style.icon}
          {style.label}
        </span>
        {detail ? <span className="text-xs text-muted-foreground">{detail}</span> : null}
      </span>
    </li>
  );
}

/** Presentational view of the API and database status. */
export function SystemStatusView({ status }: { status: SystemStatus }) {
  const serverIcon = <Server aria-hidden className="size-4 text-neon-cyan" />;
  const databaseIcon = <Database aria-hidden className="size-4 text-neon-cyan" />;

  if (status.state === "offline") {
    return (
      <ul className="divide-y" aria-label="System status">
        <StatusRow icon={serverIcon} name="API" state="down" detail={status.reason} />
        <StatusRow
          icon={databaseIcon}
          name="Database"
          state="unknown"
          detail="Checked by the API"
        />
      </ul>
    );
  }

  const database = status.checks.find((check) => check.name === "database");
  return (
    <ul className="divide-y" aria-label="System status">
      <StatusRow icon={serverIcon} name="API" state="up" detail={`v${status.version}`} />
      <StatusRow
        icon={databaseIcon}
        name="Database"
        state={database?.status ?? "unknown"}
        detail={
          database
            ? (database.error ?? `${database.latencyMs} ms`)
            : "Not reported by the API"
        }
      />
    </ul>
  );
}

export function SystemStatusSkeleton() {
  return (
    <div className="space-y-3 py-2" aria-busy="true" aria-label="Checking system status">
      <Skeleton className="h-5 w-full" />
      <Skeleton className="h-5 w-full" />
    </div>
  );
}
