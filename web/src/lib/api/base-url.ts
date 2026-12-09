import "server-only";

const DEFAULT_API_URL = "http://localhost:8080";

/**
 * Base URL of the AchievementHub API, read at request time on the server.
 * Call it after `connection()` so the value is not frozen at build time.
 */
export function apiBaseUrl(): string {
  return process.env.API_INTERNAL_URL ?? DEFAULT_API_URL;
}
