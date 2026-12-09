import "server-only";

import { connection } from "next/server";

import { SystemStatusView } from "@/components/system-status-view";
import { apiBaseUrl } from "@/lib/api/base-url";
import { fetchSystemStatus } from "@/lib/api/system-status";

/**
 * Fetches the API readiness at request time. Render it inside `<Suspense>`: with Cache
 * Components, uncached data must stream behind a boundary.
 */
export async function SystemStatusCard() {
  // Wait for a real request so the environment variable is read at runtime, not at build time.
  await connection();
  const status = await fetchSystemStatus(apiBaseUrl());
  return <SystemStatusView status={status} />;
}
