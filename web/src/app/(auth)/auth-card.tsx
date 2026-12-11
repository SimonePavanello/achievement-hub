import type { ReactNode } from "react";

import { Skeleton } from "@/components/ui/skeleton";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";

/** The card that frames an authentication page. */
export function AuthCard({
  eyebrow,
  title,
  description,
  children,
}: {
  eyebrow: string;
  title: string;
  description?: ReactNode;
  children: ReactNode;
}) {
  return (
    <Card className="arcade-panel">
      <CardHeader className="space-y-2">
        <p className="arcade-label text-neon-cyan">{eyebrow}</p>
        <CardTitle>
          <h1 className="text-2xl font-semibold tracking-tight">{title}</h1>
        </CardTitle>
        {description ? <CardDescription>{description}</CardDescription> : null}
      </CardHeader>
      <CardContent className="space-y-5">{children}</CardContent>
    </Card>
  );
}

/** Placeholder while the page asks the API whether accounts can be created. */
export function AuthFormSkeleton({ fields }: { fields: number }) {
  return (
    <div className="space-y-5" aria-hidden>
      {Array.from({ length: fields }, (_, index) => (
        <div key={index} className="space-y-2">
          <Skeleton className="h-4 w-24" />
          <Skeleton className="h-10 w-full" />
        </div>
      ))}
      <Skeleton className="h-10 w-full" />
    </div>
  );
}

/** A neutral notice inside an authentication card. */
export function AuthNotice({ children }: { children: ReactNode }) {
  return (
    <p role="status" className="rounded-md border border-neon-cyan/40 bg-neon-cyan/10 px-3 py-2 text-sm">
      {children}
    </p>
  );
}
