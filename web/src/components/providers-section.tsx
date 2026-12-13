import "server-only";

import { connection } from "next/server";

import { linkWithFormAction, startLinkAction } from "@/app/actions/accounts";

import {
  ProviderCatalog,
  ProviderList,
  ProvidersUnavailable,
} from "@/components/provider-views";
import { apiBaseUrl } from "@/lib/api/base-url";
import { fetchProviders } from "@/lib/api/providers";

/*
 * Server components that load the provider catalog at request time. Render them inside
 * <Suspense>: with Cache Components, uncached data must stream behind a boundary.
 */

export async function OverviewProviders() {
  await connection();
  const result = await fetchProviders(apiBaseUrl());
  if (result.state !== "ok") return <ProvidersUnavailable reason={result.reason} />;
  return <ProviderList providers={result.providers} />;
}

export async function AccountsProviders() {
  await connection();
  const result = await fetchProviders(apiBaseUrl());
  if (result.state !== "ok") return <ProvidersUnavailable reason={result.reason} />;
  return (
    <ProviderCatalog
      providers={result.providers}
      linkAction={startLinkAction}
      linkFormAction={linkWithFormAction}
    />
  );
}
