import { CircleAlert, ExternalLink } from "lucide-react";

import { ProviderStatusBadge } from "@/components/provider-status-badge";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Skeleton } from "@/components/ui/skeleton";
import { LINK_VALUE_PREFIX } from "@/lib/api/accounts";
import type { LinkField, Provider, ProviderSetup } from "@/lib/api/providers";
import { CAPABILITY_LABELS, linkingText, providerColor } from "@/lib/providers";

/** Compact list for the Overview page. */
export function ProviderList({ providers }: { providers: Provider[] }) {
  return (
    <ul className="divide-y">
      {providers.map((provider) => (
        <li key={provider.id} className="flex items-center justify-between gap-4 py-2.5">
          <span className="flex items-center gap-3">
            <span
              aria-hidden
              className="size-2.5 rounded-full"
              style={{ backgroundColor: providerColor(provider.id) }}
            />
            <span className="text-sm font-medium">{provider.name}</span>
          </span>
          <ProviderStatusBadge status={provider.status} />
        </li>
      ))}
    </ul>
  );
}

/** Whether this instance is ready for the provider. Shows setting names, never values. */
function SetupStatus({ setup }: { setup: ProviderSetup }) {
  if (!setup.enabled) {
    return <span>Disabled by the administrator of this instance.</span>;
  }
  if (setup.configured) {
    return <span className="text-success">Ready: the required server settings are present.</span>;
  }
  return (
    <span>
      Needs {setup.missingSettings.length === 1 ? "the server setting" : "the server settings"}{" "}
      {setup.missingSettings.map((name, index) => (
        <span key={name}>
          {index > 0 ? ", " : null}
          <code className="rounded bg-muted px-1 py-0.5 font-mono text-xs">{name}</code>
        </span>
      ))}{" "}
      (see <code className="rounded bg-muted px-1 py-0.5 font-mono text-xs">.env.example</code>).
    </span>
  );
}

/** A Server Action that links the provider named in the form's `provider` field. */
export type LinkAction = (formData: FormData) => Promise<void>;

/** The provider's link form: a public username, an optional key. Keys are write-only inputs. */
function LinkForm({
  provider,
  fields,
  action,
}: {
  provider: Provider;
  fields: LinkField[];
  action: LinkAction;
}) {
  return (
    <form action={action} aria-label={`Link ${provider.name}`} className="grid gap-3">
      <input type="hidden" name="provider" value={provider.id} />
      {fields.map((field) => {
        const id = `link-${provider.id}-${field.name}`;
        const hintId = field.description ? `${id}-hint` : undefined;
        return (
          <div key={field.name} className="grid gap-1.5">
            <Label htmlFor={id}>
              {field.label}
              {field.required ? null : (
                <span className="font-normal text-muted-foreground">(optional)</span>
              )}
            </Label>
            <Input
              id={id}
              name={`${LINK_VALUE_PREFIX}${field.name}`}
              type={field.secret ? "password" : "text"}
              required={field.required}
              maxLength={512}
              autoComplete="off"
              autoCapitalize="none"
              spellCheck={false}
              aria-describedby={hintId}
            />
            {field.description ? (
              <p id={hintId} className="text-xs text-muted-foreground">
                {field.description}
              </p>
            ) : null}
          </div>
        );
      })}
      <Button type="submit" className="justify-self-end">
        Link {provider.name}
      </Button>
    </form>
  );
}

function IntegrationCard({
  provider,
  linkAction,
  linkFormAction,
}: {
  provider: Provider;
  linkAction?: LinkAction;
  linkFormAction?: LinkAction;
}) {
  const setup = provider.setup;
  const linkable = setup?.linkable === true;
  const formFields = setup?.linkMethod === "form" ? setup.linkForm : [];
  const byForm = linkable && formFields.length > 0 && linkFormAction !== undefined;
  const byRedirect = linkable && setup?.linkMethod === "redirect" && linkAction !== undefined;
  const connectable = byForm || byRedirect;
  const preview = connectable && provider.status !== "available";
  const [primaryMethod] = provider.authMethods;
  const tracksLabel = provider.status === "available" ? "Tracks" : "Will track";

  return (
    <article
      aria-labelledby={`provider-${provider.id}`}
      className="arcade-panel flex h-full flex-col gap-4 border-t-4 p-5"
      style={{ borderTopColor: providerColor(provider.id) }}
    >
      <div className="flex items-start justify-between gap-3">
        <h3 id={`provider-${provider.id}`} className="text-lg font-semibold">
          {provider.name}
        </h3>
        <ProviderStatusBadge status={provider.status} />
      </div>

      <p className="text-sm text-muted-foreground">{provider.summary}</p>

      <dl className="grid gap-3 text-sm">
        {primaryMethod ? (
          <div>
            <dt className="arcade-label text-muted-foreground">How to link</dt>
            <dd className="mt-1">{linkingText(provider.name, primaryMethod)}</dd>
          </div>
        ) : null}
        {provider.capabilities.length > 0 ? (
          <div>
            <dt className="arcade-label text-muted-foreground">{tracksLabel}</dt>
            <dd className="mt-1 flex flex-wrap gap-1.5">
              {provider.capabilities.map((capability) => (
                <Badge key={capability} variant="secondary" className="font-normal">
                  {CAPABILITY_LABELS[capability]}
                </Badge>
              ))}
            </dd>
          </div>
        ) : null}
        {provider.metrics.length > 0 ? (
          <div>
            <dt className="arcade-label text-muted-foreground">Scores (kept separate)</dt>
            <dd className="mt-1 flex flex-wrap gap-1.5">
              {provider.metrics.map((metric) => (
                <Badge key={metric.kind} variant="outline" className="font-mono font-normal">
                  {metric.label}
                </Badge>
              ))}
            </dd>
          </div>
        ) : null}
        {preview ? (
          <div>
            <dt className="arcade-label text-muted-foreground">Preview</dt>
            <dd className="mt-1">
              Linking and synchronization work; some details are not shown yet.
            </dd>
          </div>
        ) : null}
        {provider.setup ? (
          <div>
            <dt className="arcade-label text-muted-foreground">This instance</dt>
            <dd className="mt-1">
              <SetupStatus setup={provider.setup} />
            </dd>
          </div>
        ) : null}
      </dl>

      {byForm && linkFormAction ? (
        <LinkForm provider={provider} fields={formFields} action={linkFormAction} />
      ) : null}

      <div className="mt-auto flex flex-wrap items-center justify-between gap-3 pt-2">
        <span className="text-xs text-muted-foreground">{provider.roadmap}</span>
        <div className="flex items-center gap-2">
          {provider.documentationUrl ? (
            <Button asChild variant="ghost" size="sm">
              <a href={provider.documentationUrl} target="_blank" rel="noreferrer noopener">
                API docs
                <ExternalLink aria-hidden data-icon="inline-end" />
              </a>
            </Button>
          ) : null}
          {byRedirect ? (
            <form action={linkAction}>
              <input type="hidden" name="provider" value={provider.id} />
              <Button type="submit">Link {provider.name}</Button>
            </form>
          ) : byForm ? null : (
            <Button disabled variant="outline">
              Not available yet
            </Button>
          )}
        </div>
      </div>
    </article>
  );
}

function UnavailableCard({ provider }: { provider: Provider }) {
  return (
    <li className="arcade-panel flex flex-col gap-2 p-4">
      <div className="flex items-start justify-between gap-3">
        <h3 className="font-medium">{provider.name}</h3>
        <ProviderStatusBadge status={provider.status} />
      </div>
      <p className="text-sm text-muted-foreground">{provider.unavailableReason}</p>
      {provider.roadmap ? (
        <p className="text-xs text-muted-foreground">{provider.roadmap}</p>
      ) : null}
    </li>
  );
}

/** Full catalog for the Connected Accounts page. */
export function ProviderCatalog({
  providers,
  linkAction,
  linkFormAction,
}: {
  providers: Provider[];
  /** Starts linking providers with a sign-in page. */
  linkAction?: LinkAction;
  /** Links providers with a link form. */
  linkFormAction?: LinkAction;
}) {
  const integrations = providers.filter((provider) => provider.status !== "unavailable");
  const unavailable = providers.filter((provider) => provider.status === "unavailable");

  return (
    <div className="space-y-10">
      <section aria-labelledby="integrations-title" className="space-y-4">
        <h2 id="integrations-title" className="text-lg font-semibold">
          Integrations
        </h2>
        <ul className="grid gap-4 md:grid-cols-2">
          {integrations.map((provider) => (
            <li key={provider.id}>
              <IntegrationCard
                provider={provider}
                linkAction={linkAction}
                linkFormAction={linkFormAction}
              />
            </li>
          ))}
        </ul>
      </section>

      {unavailable.length > 0 ? (
        <section aria-labelledby="unavailable-title" className="space-y-4">
          <div className="space-y-1">
            <h2 id="unavailable-title" className="text-lg font-semibold">
              Not available
            </h2>
            <p className="text-sm text-muted-foreground">
              AchievementHub only uses official, documented APIs and never asks for gaming
              passwords or browser session tokens. These platforms offer no such access today.
            </p>
          </div>
          <ul className="grid gap-3 sm:grid-cols-2 lg:grid-cols-3">
            {unavailable.map((provider) => (
              <UnavailableCard key={provider.id} provider={provider} />
            ))}
          </ul>
        </section>
      ) : null}
    </div>
  );
}

/** Shown instead of the catalog when the API cannot be reached. Nothing is guessed. */
export function ProvidersUnavailable({ reason }: { reason: string }) {
  return (
    <div role="status" className="flex items-start gap-3 rounded-lg border border-dashed p-4">
      <CircleAlert aria-hidden className="mt-0.5 size-4 shrink-0 text-destructive" />
      <div className="space-y-1 text-sm">
        <p className="font-medium">Provider list unavailable</p>
        <p className="text-muted-foreground">
          It comes from the AchievementHub API. {reason}
        </p>
      </div>
    </div>
  );
}

export function ProvidersSkeleton({ rows = 4 }: { rows?: number }) {
  return (
    <div className="space-y-3 py-2" aria-busy="true" aria-label="Loading providers">
      {Array.from({ length: rows }, (_, index) => (
        <Skeleton key={index} className="h-6 w-full" />
      ))}
    </div>
  );
}
