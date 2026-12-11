import Link from "next/link";

import { PixelCoin } from "@/components/pixel-art";
import { Button } from "@/components/ui/button";

export default function NotFound() {
  return (
    <main id="main" className="flex flex-col items-center gap-6 px-4 py-20 text-center">
      <PixelCoin className="size-14 opacity-80" />
      <h1 className="arcade-label text-xl text-neon-magenta text-glow">Game over</h1>
      <p className="max-w-md text-muted-foreground">
        This page does not exist. Continue from the overview?
      </p>
      <Button asChild>
        <Link href="/">Continue</Link>
      </Button>
    </main>
  );
}
