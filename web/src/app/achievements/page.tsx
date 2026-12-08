import type { Metadata } from "next";

import { EmptyState } from "@/components/empty-state";
import { PageHeader } from "@/components/page-header";

export const metadata: Metadata = { title: "Achievements" };

export default function AchievementsPage() {
  return (
    <div className="space-y-8">
      <PageHeader
        eyebrow="Hall of fame"
        title="Achievements"
        description="Unlocked, missing and secret achievements with icons, descriptions, unlock dates and rarity."
      />
      <EmptyState
        title="No medals yet"
        description="Achievements appear after your first sync. When a provider does not supply a detail (for example a hidden description or an unlock date), AchievementHub says so instead of guessing."
      />
    </div>
  );
}
