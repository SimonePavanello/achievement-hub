import type { LucideIcon } from "lucide-react";

interface StatTileProps {
  label: string;
  icon: LucideIcon;
  /** Formatted value. Leave undefined when there is no data: no zeros are invented. */
  value?: string;
  /** Shown when `value` is undefined, e.g. "Not synced yet". */
  emptyHint: string;
}

export function StatTile({ label, icon: Icon, value, emptyHint }: StatTileProps) {
  return (
    <div className="arcade-panel flex flex-col gap-3 p-4">
      <div className="flex items-center justify-between gap-2">
        <span className="text-sm text-muted-foreground">{label}</span>
        <Icon aria-hidden className="size-4 text-neon-purple" />
      </div>
      {value === undefined ? (
        <div>
          <span aria-hidden className="font-mono text-3xl font-semibold text-muted-foreground/60">
            ---
          </span>
          <p className="mt-1 text-xs text-muted-foreground">
            <span className="sr-only">No data. </span>
            {emptyHint}
          </p>
        </div>
      ) : (
        <span className="font-mono text-3xl font-semibold">{value}</span>
      )}
    </div>
  );
}
