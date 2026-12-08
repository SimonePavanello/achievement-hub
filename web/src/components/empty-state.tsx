import type { ReactNode } from "react";

import { PixelTrophy } from "@/components/pixel-art";

interface EmptyStateProps {
  title: string;
  description: ReactNode;
  /** Optional replacement for the default pixel trophy. */
  illustration?: ReactNode;
  children?: ReactNode;
}

/** Honest empty state: explains what will appear here and what is needed first. */
export function EmptyState({ title, description, illustration, children }: EmptyStateProps) {
  return (
    <section
      aria-label={title}
      className="arcade-panel flex flex-col items-center gap-4 px-6 py-12 text-center"
    >
      <div className="size-16 opacity-90">{illustration ?? <PixelTrophy className="size-full" />}</div>
      <h2 className="arcade-label text-sm text-neon-yellow">{title}</h2>
      <p className="max-w-xl text-sm text-muted-foreground">{description}</p>
      {children ? <div className="flex flex-wrap justify-center gap-2">{children}</div> : null}
    </section>
  );
}
