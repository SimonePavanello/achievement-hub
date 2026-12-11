import type { ReactNode } from "react";

import { Brand } from "@/components/app-shell";

/** Sign-in and registration: a single card, without the application frame. */
export default function AuthLayout({ children }: { children: ReactNode }) {
  return (
    <main id="main" className="flex min-h-dvh items-center justify-center px-4 py-10">
      <div className="w-full max-w-md animate-rise-in space-y-8">
        <div className="arcade-marquee flex justify-center rounded-lg border p-4">
          <Brand />
        </div>
        {children}
      </div>
    </main>
  );
}
