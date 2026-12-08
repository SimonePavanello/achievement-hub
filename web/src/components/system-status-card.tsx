import "server-only";

import { connection } from "next/server";

import { SystemStatusView } from "@/components/system-status-view";
import { fetchSystemStatus } from "@/lib/api/system-status";

const DEFAULT_API_URL = "http://localhost:8080";

/**
 * Fetches the API readiness at request time. Render it inside `<Suspense>`: with Cache
 * Components, uncached data must stream behind a boundary.
 */
export async function SystemStatusCard() {
  // Wait for a real request so the environment variable is read at runtime, not at build time.
  await connection();
  const status = await fetchSystemStatus(process.env.API_INTERNAL_URL ?? DEFAULT_API_URL);
  return <SystemStatusView status={status} />;
}
