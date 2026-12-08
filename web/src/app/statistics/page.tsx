import type { Metadata } from "next";

import { EmptyState } from "@/components/empty-state";
import { PageHeader } from "@/components/page-header";

export const metadata: Metadata = { title: "Statistics" };

export default function StatisticsPage() {
  return (
    <div className="space-y-8">
      <PageHeader
        eyebrow="High scores"
        title="Statistics"
        description="Achievements over time, completed games, monthly progress and how your activity spreads across providers."
      />
      <EmptyState
        title="Not enough data"
        description="Charts need synced data, and they only compare like with like. Achievement counts and completion rates can be combined across providers; Gamerscore, RetroAchievements points and trophy grades always stay separate."
      />
    </div>
  );
}
