import { Ban, CircleCheck, CircleDashed, Hourglass, type LucideIcon } from "lucide-react";
import { cn } from "cn";

import { Badge } from "@/components/ui/badge";
import type { IntegrationStatus } from "@/lib/api/providers";
import { STATUS_LABELS } from "@/lib/providers";

const STATUS_STYLES: Record<IntegrationStatus, { icon: LucideIcon; className: string }> = {
  available: {
    icon: CircleCheck,
    className: "border-success/40 bg-success/10 text-success",
  },
  in_development: {
    icon: Hourglass,
    className: "border-neon-cyan/40 bg-neon-cyan/10 text-neon-cyan",
  },
  planned: {
    icon: CircleDashed,
    className: "border-neon-purple/40 bg-neon-purple/10 text-neon-purple",
  },
  unavailable: {
    icon: Ban,
    className: "border-border bg-muted text-muted-foreground",
  },
};

/** Integration status as text plus icon; colour is never the only signal. */
export function ProviderStatusBadge({
  status,
  className,
}: {
  status: IntegrationStatus;
  className?: string;
}) {
  const { icon: Icon, className: statusClassName } = STATUS_STYLES[status];
  return (
    <Badge variant="outline" className={cn("gap-1 font-medium", statusClassName, className)}>
      <Icon aria-hidden className="size-3" />
      {STATUS_LABELS[status]}
    </Badge>
  );
}
