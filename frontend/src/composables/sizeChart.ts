import type { HistoryPoint } from './api';
import { UNITS } from './format';

export type ExistingPoint = HistoryPoint & { size_bytes: number };

const DAY_MS = 86_400_000;

export const timeOf = (point: HistoryPoint) => Date.parse(point.completed_at);

/**
 * Split points into runs to join with a line.
 *
 * A run ends where the folder did not exist, or where scans seem to have been missed: a wait of more
 * than two days that is also much longer than the ones around it. Older scans are thinned out to one
 * a week, so a fixed limit would not do.
 */
export function runs(points: HistoryPoint[]): ExistingPoint[][] {
  const waits = points.slice(1).map((point, index) => timeOf(point) - timeOf(points[index]));
  const isMissed = (index: number) => {
    const around = Math.max(waits[index - 1] ?? 0, waits[index + 1] ?? 0);
    return waits[index] > 2 * DAY_MS && around > 0 && waits[index] > 2.5 * around;
  };
  const result: ExistingPoint[][] = [];
  let run: ExistingPoint[] = [];
  points.forEach((point, index) => {
    if (point.size_bytes === null || (index > 0 && isMissed(index - 1))) {
      if (run.length > 0) result.push(run);
      run = [];
    }
    if (point.size_bytes !== null) run.push(point as ExistingPoint);
  });
  if (run.length > 0) result.push(run);
  return result;
}

export interface Tick {
  size: number;
  label: string;
}

/** Round sizes for the axis, covering the given ones and all in the same unit. */
export function axisTicks(lowest: number, highest: number): Tick[] {
  const power1024 = Math.floor(Math.log2(Math.max(highest, 1)) / 10);
  const unit = 1024 ** power1024;
  const [low, high] = [lowest / unit, highest / unit];
  const finest = unit === 1 || high >= 10 ? 1 : 0.1;
  const rough = Math.max((high - low) / 2, finest);
  const power = 10 ** Math.floor(Math.log10(rough));
  const step = [1, 2, 5, 10].map((factor) => factor * power).find((size) => size >= rough * 0.999)!;
  const first = Math.floor(low / step + 1e-9);
  const last = Math.max(Math.ceil(high / step - 1e-9), first + 1);
  return Array.from({ length: last - first + 1 }, (_, index) => {
    const value = (first + index) * step;
    return { size: value * unit, label: `${value.toFixed(step < 1 ? 1 : 0)} ${UNITS[power1024]}` };
  });
}

/** The point whose time is closest. */
export function closestPoint(points: ExistingPoint[], time: number): ExistingPoint | undefined {
  return points.reduce<ExistingPoint | undefined>(
    (best, point) =>
      best && Math.abs(timeOf(best) - time) <= Math.abs(timeOf(point) - time) ? best : point,
    undefined,
  );
}
