import type { Metadata } from "next";

import { EmptyState } from "@/components/empty-state";
import { PageHeader } from "@/components/page-header";

export const metadata: Metadata = { title: "Collections" };

export default function CollectionsPage() {
  return (
    <div className="space-y-8">
      <PageHeader
        eyebrow="Multi-game cartridges"
        title="Collections"
        description="Split bundles that a platform treats as one game into the games they really contain, each with its own progress."
      />
      <EmptyState
        title="No collections yet"
        description="Some releases bundle several games under one entry, such as Kingdom Hearts HD 1.5+2.5 ReMIX on Steam. Collection mappings will assign each achievement to the game it belongs to. Mappings are versioned files you can edit and share."
      />
    </div>
  );
}
