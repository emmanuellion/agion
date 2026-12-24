import { useEffect, useRef } from "react";
import { startSeason, type SeasonKind } from "../../lib/seasonScene";

export type { SeasonKind };

/** The season of a date, by its month (northern hemisphere). */
export function seasonOf(date = new Date()): SeasonKind {
  const month = date.getMonth();
  if (month === 11 || month <= 1) return "winter";
  if (month <= 4) return "spring";
  if (month <= 7) return "summer";
  return "autumn";
}

/**
 * The scene over an empty conversation: snowflakes, petals, fireflies or
 * leaves in 3D. The pointer moves the camera and pushes what it touches; a
 * click sends a gust.
 */
export function Season({ date }: { date?: Date }) {
  const kind = seasonOf(date);
  const ref = useRef<HTMLCanvasElement>(null);
  useEffect(() => {
    const canvas = ref.current;
    if (!canvas) return;
    return startSeason(canvas, kind);
  }, [kind]);
  return (
    <div className={`season season--${kind}`} aria-hidden>
      <canvas ref={ref} className="season__canvas" />
    </div>
  );
}
