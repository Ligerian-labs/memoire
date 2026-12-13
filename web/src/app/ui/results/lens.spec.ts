import { Value } from '../../api/values';
import {
  Row,
  Lens,
  biggestShift,
  bands,
  distribution,
  emptyFilter,
  selectRows,
  validRange,
} from './lens';
import { flow, suggestedAxes } from './flow';
import { references } from './memories';
import { serialize } from './export';

const rows = (...values: Value[][]): Row[] => values.map((values, index) => ({ values, index }));
const fields = (...names: string[]) => names.map((name) => ({ name, decltype: null }));
const a: Value = { type: 'integer', value: '9223372036854775806' };
const b: Value = { type: 'integer', value: '9223372036854775807' };

describe('Result filters', () => {
  it('keeps exact mixed numeric order and never treats text as a number', () => {
    const all = rows([b], ['2'], [2], [a], [null], [{ type: 'real', value: '-Infinity' }]);
    const lens = new Lens();
    lens.sort(0, false);
    expect(selectRows(all, lens.criteria(), lens.order()).map((r) => r.index)).toEqual([
      4, 5, 2, 3, 0, 1,
    ]);
    lens.setFilter({ ...emptyFilter(0), min: '9223372036854775807' });
    expect(selectRows(all, lens.criteria())).toEqual([all[0]]);
    expect(
      validRange({ ...emptyFilter(0), min: '9223372036854775807', max: '9223372036854775806' }),
    ).toBe(false);
  });
  it('unions inclusions within a column and intersects across columns, keeping pins independent', () => {
    const all = rows([null, 1], ['NULL', 1], ['', 2], [null, 2], [null, '2']);
    const lens = new Lens();
    lens.toggle(0, null, 'include');
    lens.toggle(0, '', 'include');
    lens.pin.set(lens.criteria());
    lens.toggle(1, 2, 'include');
    lens.toggle(0, '', 'exclude');
    expect(selectRows(all, lens.criteria())).toEqual([all[3]]);
    lens.swap();
    expect(selectRows(all, lens.criteria()).map((r) => r.index)).toEqual([0, 2, 3, 4]);
    lens.clear();
    expect(selectRows(all, lens.pin()!)).toEqual([all[3]]);
  });
  it('sorts equal values by the next field and then by original position', () => {
    const all = rows(['b', 1], ['a', 1], ['a', 2], ['a', 1]);
    const lens = new Lens();
    lens.sort(0, false);
    lens.sort(1, true);
    lens.sort(1, true);
    expect(selectRows(all, lens.criteria(), lens.order()).map((r) => r.index)).toEqual([
      2, 1, 3, 0,
    ]);
  });
  it('produces non-overlapping rank bands and retains zero-count values', () => {
    const all = rows([a], [a], [b], [1], [null], ['1']);
    const buckets = distribution(all, new Set([0, 2]), new Set([1, 5]), 0);
    expect(buckets).toHaveLength(5);
    expect(bands(buckets, 2)).toEqual([
      { min: '1', max: '1', total: 1, live: 0, pinned: 0 },
      { min: '9223372036854775806', max: '9223372036854775807', total: 3, live: 2, pinned: 1 },
    ]);
  });
  it('exports tagged JSON without alias collisions, quotes CSV and protects spreadsheet formulas', () => {
    const all = rows([a, b], ['=1+1', 'a,"b"'], [null, { type: 'blob', value: 'AQ==' }]);
    const columns = fields('id', 'id');
    expect(JSON.parse(serialize(columns, all, 'json'))).toEqual({
      columns,
      rows: all.map((r) => r.values),
    });
    expect(serialize(columns, all, 'csv')).toContain(`"'=1+1","a,""b"""\r\n,"AQ=="`);
  });
  it('deduplicates memory references in the order of the filtered results', () => {
    const id = 'mem_01JD0Q7ZQ5Y8W1N3K4M5P6R7S8';
    expect(
      references(
        fields('id', 'title'),
        rows(['mem_invalid', ''], [id, 'Fly'], [id.toLowerCase(), 'Second']),
        50,
      ),
    ).toEqual([{ id, title: 'Fly', row: 52 }]);
  });
});

describe('Flow', () => {
  it('uses the memory dimensions and provides a filter that exactly selects each ribbon, including Other', () => {
    const all = Array.from({ length: 90 }, (_, i) => ({
      index: i,
      values: [i, 'fact', 'Agent ' + (i % 12), i % 2 ? 'confirmed' : 'inferred'],
    }));
    const axes = suggestedAxes(fields('id', 'kind', 'author_agent', 'status'), all);
    expect(axes).toEqual([2, 1, 3]);
    const model = flow(all, axes, new Set([0, 1, 2]));
    expect(model.paths.reduce((n, p) => n + p.live, 0)).toBe(3);
    expect(model.stages[0].groups).toHaveLength(6);
    for (const p of model.paths) {
      const filtered = selectRows(all, { search: '', filters: p.groups.map((g) => g.filter) });
      expect(filtered).toHaveLength(p.total);
      expect(p.d).not.toContain('NaN');
    }
  });
});

describe('Cohort comparison', () => {
  it('surfaces a repeated value outside the filtered field even when every id changes', () => {
    const all = rows([1, 'A', 'ready'], [2, 'A', 'ready'], [3, 'B', 'late'], [4, 'B', 'ready']);
    expect(biggestShift(all, new Set([2, 3]), new Set([0, 1]), new Set([1]))).toEqual({
      column: 2,
      name: 'ready',
      then: 100,
      now: 50,
    });
  });
});
