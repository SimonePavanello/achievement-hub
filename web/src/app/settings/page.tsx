import type { Metadata } from "next";

import { AppearanceSettings } from "@/components/appearance-settings";
import { PageHeader } from "@/components/page-header";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";

export const metadata: Metadata = { title: "Settings" };

export default function SettingsPage() {
  return (
    <div className="space-y-8">
      <PageHeader
        eyebrow="Options"
        title="Settings"
        description="Adjust how AchievementHub looks on this device."
      />
      <Card>
        <CardHeader>
          <CardTitle>Appearance</CardTitle>
          <CardDescription>
            Saved in this browser only. Account settings arrive with AchievementHub accounts.
          </CardDescription>
        </CardHeader>
        <CardContent>
          <AppearanceSettings />
        </CardContent>
      </Card>
    </div>
  );
}
