import type { Metadata } from "next";
import Link from "next/link";

import { EmptyState } from "@/components/empty-state";
import { PageHeader } from "@/components/page-header";
import { Button } from "@/components/ui/button";

export const metadata: Metadata = { title: "My Games" };

export default function GamesPage() {
  return (
    <div className="space-y-8">
      <PageHeader
        eyebrow="Select your game"
        title="My Games"
        description="Your library across every connected provider: search, filter by provider or platform, and sort by completion."
      />
      <EmptyState
        title="Library empty"
        description="Games appear here after you connect an account and its first sync finishes. The same game owned on several platforms is shown once, with each platform's progress kept separate."
      >
        <Button asChild variant="outline">
          <Link href="/accounts">Connected accounts</Link>
        </Button>
      </EmptyState>
    </div>
  );
}
