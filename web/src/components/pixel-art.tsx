import type { SVGProps } from "react";

/**
 * Tiny pixel-art sprites, used sparingly (logo, empty states, medals).
 * Each sprite is a grid of characters; `.` is transparent, other characters map to a palette.
 */

type Palette = Record<string, string>;

interface PixelSpriteProps extends Omit<SVGProps<SVGSVGElement>, "children"> {
  rows: readonly string[];
  palette: Palette;
  /** Accessible name. Omit for decorative sprites. */
  title?: string;
}

export function PixelSprite({ rows, palette, title, ...props }: PixelSpriteProps) {
  const width = Math.max(...rows.map((row) => row.length));
  const height = rows.length;
  const decorative = !title;

  return (
    <svg
      viewBox={`0 0 ${width} ${height}`}
      shapeRendering="crispEdges"
      role={decorative ? undefined : "img"}
      aria-hidden={decorative ? true : undefined}
      {...props}
    >
      {title ? <title>{title}</title> : null}
      {rows.flatMap((row, y) =>
        Array.from(row).map((cell, x) => {
          const fill = palette[cell];
          if (cell === "." || !fill) return null;
          return <rect key={`${x}-${y}`} x={x} y={y} width={1} height={1} fill={fill} />;
        }),
      )}
    </svg>
  );
}

const COIN_ROWS = [
  "....OOOO....",
  "..OOYYYYOO..",
  ".OYYLLYYYSO.",
  ".OYLYYOYYSO.",
  "OYLYYOOYYYSO",
  "OYYYYYOYYYSO",
  "OYYYYYOYYYSO",
  "OYYYYYOYYYSO",
  ".OYYYOOOYSO.",
  ".OSYYYYYSSO.",
  "..OOSSSSOO..",
  "....OOOO....",
] as const;

const COIN_PALETTE: Palette = {
  O: "#7a4f00",
  Y: "#ffd23f",
  L: "#fff3b0",
  S: "#e0a800",
};

export function PixelCoin(props: Omit<PixelSpriteProps, "rows" | "palette">) {
  return <PixelSprite rows={COIN_ROWS} palette={COIN_PALETTE} {...props} />;
}

const TROPHY_ROWS = [
  "..OOOOOOOO..",
  "OOOYYYYLYOOO",
  "O.OYYYYLYO.O",
  "O.OYYYYYYO.O",
  ".OOYYYYYYOO.",
  "...OYYYYO...",
  "....OYYO....",
  ".....OO.....",
  ".....OO.....",
  "...OOOOOO...",
  "...OSSSSO...",
  "...OOOOOO...",
] as const;

const TROPHY_PALETTE: Palette = {
  O: "#7a4f00",
  Y: "#ffd23f",
  L: "#fff3b0",
  S: "#b37bff",
};

export function PixelTrophy(props: Omit<PixelSpriteProps, "rows" | "palette">) {
  return <PixelSprite rows={TROPHY_ROWS} palette={TROPHY_PALETTE} {...props} />;
}
