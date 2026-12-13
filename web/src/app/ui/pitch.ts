import { Value } from '../api/values';

// Map each numeric column independently into one octave. NULL, non-finite
// values and tagged 64-bit integers are rests, never coerced to JS numbers.
export function numericRanges(rows: Value[][]) {
  const ranges = new Map<number, { min: number; max: number }>();
  for (const row of rows) {
    row.forEach((value, i) => {
      if (typeof value !== 'number' || !Number.isFinite(value)) return;
      const range = ranges.get(i);
      if (!range) ranges.set(i, { min: value, max: value });
      else {
        range.min = Math.min(value, range.min);
        range.max = Math.max(value, range.max);
      }
    });
  }
  return ranges;
}

export function pitch(value: Value, range?: { min: number; max: number }): number | null {
  if (!range || typeof value !== 'number' || !Number.isFinite(value)) return null;
  const { min, max } = range;
  if (max === min) return 0;
  // Opposite signs can overflow the subtraction for very large reals.
  const scale = Number.isFinite(max - min) ? 1 : 2;
  return Math.round(12 * ((value / scale - min / scale) / (max / scale - min / scale)));
}
