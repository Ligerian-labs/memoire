import { Column } from '../../api/memoire';
import { Row, Filter, emptyFilter, key, label } from './lens';

const colors = ['#c2ff49', '#73d9ff', '#ba98ff', '#ffb467', '#ff859a', '#98aaa1'];

export function suggestedAxes(fields: Column[], rows: Row[]) {
  const priority = ['author_agent', 'agent', 'kind', 'status'];
  const sample = rows.slice(0, 100);
  return fields
    .map(({ name }, column) => {
      const rank = priority.indexOf(name.toLowerCase());
      const size = new Set(sample.map((r) => key(r.values[column]))).size;
      return { column, rank: rank !== -1 ? rank : 4 + (size === 1 ? 101 : size) };
    })
    .sort((a, b) => a.rank - b.rank)
    .slice(0, 3)
    .map((axis) => axis.column);
}

interface Group {
  name: string;
  filter: Filter;
  total: number;
  live: number;
  y: number;
  height: number;
  color: string;
  cursor: number;
}
function axis(rows: Row[], column: number) {
  const counts = new Map<string, { value: Row['values'][number]; n: number }>();
  for (const row of rows) {
    const value = row.values[column],
      id = key(value);
    const item = counts.get(id);
    if (item) item.n++;
    else counts.set(id, { value, n: 1 });
  }
  const top = [...counts.values()]
    .sort((a, b) => b.n - a.n)
    .slice(0, counts.size > 6 ? 5 : 6)
    .map((v) => v.value);
  const lookup = new Map(top.map((v, i) => [key(v), i]));
  const groups: Group[] = top.map((value, i) => ({
    name: label(value),
    filter: { ...emptyFilter(column), include: [value] },
    total: 0,
    live: 0,
    y: 0,
    height: 0,
    color: colors[i],
    cursor: 0,
  }));
  if (counts.size > top.length)
    groups.push({
      name: 'Other (' + (counts.size - top.length) + ')',
      filter: { ...emptyFilter(column), exclude: top },
      total: 0,
      live: 0,
      y: 0,
      height: 0,
      color: colors[5],
      cursor: 0,
    });
  return { column, groups, lookup };
}

// One continuous ribbon per tuple, at most 6³. Lay out the complete result
// on the same axes so narrowing a selection never moves the targets.
export function flow(rows: Row[], axes: number[], live: Set<number>) {
  const stages = axes.map((column) => axis(rows, column));
  const paths = new Map<string, { groups: Group[]; total: number; live: number }>();
  for (const row of rows) {
    const tuple = stages.map((s) => s.lookup.get(key(row.values[s.column])) ?? s.groups.length - 1);
    const id = tuple.join('/');
    const groups = tuple.map((n, i) => stages[i].groups[n]);
    const path = paths.get(id) ?? { groups, total: 0, live: 0 };
    paths.set(id, path);
    path.total++;
    const selected = live.has(row.index);
    if (selected) path.live++;
    for (const g of groups) {
      g.total++;
      if (selected) g.live++;
    }
  }
  const ribbons = [...paths.values()];
  // Keep a minimum label lane even for singleton categories. The same scale
  // across all columns gives a row the same thickness at every stage.
  const height = 300;
  const unit =
    (height - 36 * Math.max(...stages.map((s) => s.groups.length))) / Math.max(1, rows.length);
  for (const stage of stages) {
    let y = 0;
    const gap = (height - unit * rows.length) / stage.groups.length;
    for (const group of stage.groups) {
      group.height = unit * group.total;
      group.y = group.cursor = y + gap / 2;
      y += group.height + gap;
    }
  }
  return {
    stages,
    paths: ribbons.map((p) => {
      const y = p.groups.map((g) => {
        const mid = g.cursor + (unit * p.total) / 2;
        g.cursor += unit * p.total;
        return mid;
      });
      const d =
        axes.length === 3
          ? `M90 ${y[0]} C300 ${y[0]} 300 ${y[1]} 500 ${y[1]} S700 ${y[2]} 910 ${y[2]}`
          : `M90 ${y[0]} C500 ${y[0]} 500 ${y[1]} 910 ${y[1]}`;
      return {
        ...p,
        d,
        width: unit * p.total,
        share: unit * p.live,
        title: p.groups.map((g) => g.name).join(' → '),
      };
    }),
  };
}
