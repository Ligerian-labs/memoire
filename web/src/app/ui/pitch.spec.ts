import { numericRanges, pitch } from './pitch';

describe('row playback', () => {
  it('maps numeric columns to their own octaves and leaves other values alone', () => {
    const ranges = numericRanges([
      [10, '2', -4],
      [20, null, 0],
      [30, { type: 'integer', value: '9007199254740993' }, 4],
    ]);
    expect(ranges.size).toBe(2);
    expect(pitch(20, ranges.get(0))).toBe(6);
    expect(pitch(-4, ranges.get(2))).toBe(0);
    expect(pitch(4, ranges.get(2))).toBe(12);
    expect(pitch(null, ranges.get(2))).toBeNull();
    expect(pitch('2', ranges.get(0))).toBeNull();
  });
  it('keeps pitch finite for constant and extreme values', () => {
    const ranges = numericRanges([
      [7, -Number.MAX_VALUE],
      [7, Number.MAX_VALUE],
    ]);
    expect(pitch(7, ranges.get(0))).toBe(0);
    expect(pitch(0, ranges.get(1))).toBe(6);
    expect(pitch(Number.MAX_VALUE, ranges.get(1))).toBe(12);
  });
});
