"use client";

import { useState } from "react";

import { Button } from "@/components/ui/button";

/** Unlinks after a confirmation: the account's synchronized data is deleted with it. */
export function UnlinkButton({
  accountId,
  label,
  action,
}: {
  accountId: string;
  label: string;
  action: (formData: FormData) => Promise<void>;
}) {
  const [confirming, setConfirming] = useState(false);
  if (!confirming) {
    return (
      <Button variant="ghost" size="sm" onClick={() => setConfirming(true)}>
        Unlink
      </Button>
    );
  }
  return (
    <form action={action} className="flex flex-wrap items-center justify-end gap-2">
      <input type="hidden" name="account" value={accountId} />
      <span className="text-xs text-muted-foreground">
        Unlink {label}? Its synchronized data is deleted.
      </span>
      <Button type="submit" variant="destructive" size="sm">
        Unlink
      </Button>
      <Button type="button" variant="ghost" size="sm" onClick={() => setConfirming(false)}>
        Cancel
      </Button>
    </form>
  );
}
