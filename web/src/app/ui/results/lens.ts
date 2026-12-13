import { signal } from '@angular/core';
import { Value, plain } from '../../api/values';

export type Row = { index: number; values: Value[] };
export type Sort = { column: number; direction: 1 | -1 };
export type Filter = {
  column: number;
  include: Value[];
  exclude: Value[];
  contains: string;
  min: string;
  max: string;
};
export type Criteria = { search: string; filters: Filter[] };

export function emptyFilter(column: number): Filter {
  return { column, include: [], exclude: [], contains: '', min: '', max: '' };
}

export function label(value: Value): string {
  if (value === null) return 'NULL';
  if (value === '') return 'Empty string';
  if (value === 'NULL' || value === 'Empty string') return JSON.stringify(value);
  if (typeof value === 'object' && value.type === 'blob') return 'blob · ' + value.value;
  return plain(value);
}

export function key(value: Value) {
  return value !== null && typeof value === 'object'
    ? value.type + ':' + value.value
    : typeof value + ':' + value;
}

export function has(values: Value[], value: Value) {
  return values.some((v) => key(v) === key(value));
}

function numeric(value: Value) {
  if (typeof value === 'number') return value;
  if (value && typeof value === 'object') {
    if (value.type === 'integer') return BigInt(value.value);
    if (value.type === 'real') return Number(value.value);
  }
  return null;
}

function bound(text: string) {
  return /^[+-]?\d+$/.test(text) ? BigInt(text) : Number(text);
}

export function validBound(text: string) {
  return (
    !text ||
    (/^[+-]?(?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?$/i.test(text) && Number.isFinite(Number(text)))
  );
}

export function validRange(filter: Filter) {
  return (
    validBound(filter.min) &&
    validBound(filter.max) &&
    (!filter.min || !filter.max || bound(filter.min) <= bound(filter.max))
  );
}

// Compare integers to reals directly. Converting both to Number would tie adjacent i64s.
export function compare(a: Value, b: Value) {
  if (a === b) return 0;
  if (a === null || b === null) return a === null ? -1 : 1;
  const x = numeric(a),
    y = numeric(b);
  if (x !== null && y !== null) return x < y ? -1 : x > y ? 1 : 0;
  if (x !== null || y !== null) return x !== null ? -1 : 1;
  if (typeof a !== typeof b) return typeof a === 'string' ? -1 : 1;
  const left = plain(a),
    right = plain(b);
  return left < right ? -1 : left > right ? 1 : 0;
}

function predicate(filter: Filter) {
  const include = new Set(filter.include.map(key));
  const exclude = new Set(filter.exclude.map(key));
  const contains = filter.contains.toLowerCase();
  const min = filter.min ? bound(filter.min) : null;
  const max = filter.max ? bound(filter.max) : null;
  return (row: Row) => {
    const v = row.values[filter.column];
    if ((include.size && !include.has(key(v))) || (exclude.size && exclude.has(key(v))))
      return false;
    if (contains && (v === null || !plain(v).toLowerCase().includes(contains))) return false;
    if (min !== null || max !== null) {
      const n = numeric(v);
      return n !== null && (min === null || n >= min) && (max === null || n <= max);
    }
    return true;
  };
}

export function selectRows(rows: Row[], criteria: Criteria, order: Sort[] = []) {
  const tests = criteria.filters.map(predicate);
  const search = criteria.search.toLowerCase();
  const result = rows.filter(
    (row) =>
      tests.every((test) => test(row)) &&
      (!search ||
        row.values.some((v) => (v === null ? 'null' : plain(v).toLowerCase()).includes(search))),
  );
  if (order.length)
    result.sort((a, b) => {
      for (const { column, direction } of order) {
        const d = compare(a.values[column], b.values[column]);
        if (d) return direction * d;
      }
      return a.index - b.index;
    });
  return result;
}

export function description(f: Filter) {
  return [
    f.include.length ? '= ' + f.include.map(label).join(' or ') : '',
    f.exclude.length ? '≠ ' + f.exclude.map(label).join(', ') : '',
    f.contains ? 'contains ' + f.contains : '',
    f.min ? '≥ ' + f.min : '',
    f.max ? '≤ ' + f.max : '',
  ]
    .filter(Boolean)
    .join(' · ');
}

// Each result owns its filters. Pins hold criteria rather than a second copy of the data.
export class Lens {
  readonly criteria = signal<Criteria>({ search: '', filters: [] });
  readonly pin = signal<Criteria | null>(null);
  readonly order = signal<Sort[]>([]);
  readonly column = signal<number | null>(null);
  readonly profiles = signal(true);
  readonly flow = signal(false);
  readonly axes = signal<number[] | null>(null);
  readonly hidden = signal(new Set<number>());

  showAll() {
    this.hidden.set(new Set());
  }

  toggleField(column: number) {
    const hidden = new Set(this.hidden());
    if (hidden.has(column)) hidden.delete(column);
    else hidden.add(column);
    this.hidden.set(hidden);
  }

  filter(column: number) {
    return this.criteria().filters.find((f) => f.column === column) ?? emptyFilter(column);
  }
  setFilter(next: Filter) {
    if (!validRange(next)) return;
    this.criteria.update((c) => ({
      ...c,
      filters: [
        ...c.filters.filter((f) => f.column !== next.column),
        ...(next.include.length || next.exclude.length || next.min || next.max || next.contains
          ? [next]
          : []),
      ],
    }));
  }
  toggle(column: number, value: Value, which: 'include' | 'exclude') {
    const f = this.filter(column);
    const remove = (values: Value[]) => values.filter((v) => key(v) !== key(value));
    this.setFilter({
      ...f,
      include: remove(f.include),
      exclude: remove(f.exclude),
      [which]: has(f[which], value) ? remove(f[which]) : [...f[which], value],
    });
  }
  sort(column: number, multi: boolean) {
    const previous = this.order().find((s) => s.column === column);
    const other = multi ? this.order().filter((s) => s.column !== column) : [];
    if (previous?.direction !== -1) other.push({ column, direction: previous ? -1 : 1 });
    this.order.set(other);
  }
  clear() {
    this.criteria.set({ search: '', filters: [] });
  }
  swap() {
    const pin = this.pin();
    if (!pin) return;
    this.pin.set(this.criteria());
    this.criteria.set(pin);
  }
}

export interface Bucket {
  value: Value;
  total: number;
  live: number;
  pinned: number;
}

// All values remain selectable when a filter leaves no matching rows.
export function distribution(
  rows: Row[],
  live: ReadonlySet<number>,
  pinned: ReadonlySet<number>,
  column: number,
) {
  const groups = new Map<string, Bucket>();
  for (const { values, index } of rows) {
    const value = values[column],
      id = key(value);
    let b = groups.get(id);
    if (!b) {
      b = { value, total: 0, live: 0, pinned: 0 };
      groups.set(id, b);
    }
    b.total++;
    if (live.has(index)) b.live++;
    if (pinned.has(index)) b.pinned++;
  }
  return Array.from(groups.values()).sort((a, b) => b.total - a.total);
}

// Partition observed values by rank, without rounding boundaries or splitting ties.
export function bands(buckets: Bucket[], limit = 24) {
  const sorted = buckets
    .filter((b) => numeric(b.value) !== null && Number.isFinite(Number(plain(b.value))))
    .sort((a, b) => compare(a.value, b.value));
  const n = Math.min(limit, sorted.length);
  return Array.from({ length: n }, (_, i) => {
    const part = sorted.slice(
      Math.floor((i * sorted.length) / n),
      Math.floor(((i + 1) * sorted.length) / n),
    );
    return {
      min: plain(part[0].value),
      max: plain(part.at(-1)!.value),
      total: part.reduce((sum, b) => sum + b.total, 0),
      live: part.reduce((sum, b) => sum + b.live, 0),
      pinned: part.reduce((sum, b) => sum + b.pinned, 0),
    };
  });
}

/** Surface a change outside the filter fields, skipping one-off IDs and
 * bounding work on wide schemas. This is a share difference, not a causal claim. */
export function biggestShift(
  rows: Row[],
  live: Set<number>,
  pinned: Set<number>,
  excluded: Set<number>,
) {
  if (!live.size || !pinned.size) return null;
  let best: { column: number; name: string; now: number; then: number } | null = null;
  let largest = 0;
  const limit = Math.min(rows[0]?.values.length ?? 0, 32);
  for (let column = 0; column < limit; column++) {
    if (excluded.has(column)) continue;
    for (const b of distribution(rows, live, pinned, column)) {
      if (b.total < 2) continue;
      const now = b.live / live.size;
      const then = b.pinned / pinned.size;
      const delta = Math.abs(now - then);
      if (delta > largest) {
        largest = delta;
        best = {
          column,
          name: label(b.value),
          now: Math.round(now * 1000) / 10,
          then: Math.round(then * 1000) / 10,
        };
      }
    }
  }
  return largest >= 0.001 ? best : null;
}
