import { Column } from '../api/memoire';
import { Value } from '../api/values';
import { Lens } from '../ui/results/lens';

export function identifier(name: string) {
  return '"' + name.replaceAll('"', '""') + '"';
}

// Move local table filters into a reviewable read draft. Identifiers come from
// the schema. User input and selected data travel separately as bindings.
export function tableQuery(name: string, columns: Column[], lens: Lens) {
  const params: Value[] = [];
  const conditions: string[] = [];
  const field = (i: number) => identifier(columns[i].name);
  const bind = (v: Value) => {
    if (v && typeof v === 'object' && v.type === 'real')
      return v.value === 'Infinity' ? '1e999' : '-1e999';
    params.push(v);
    return '?' + params.length;
  };
  const { search, filters } = lens.criteria();
  if (search) {
    const term = bind(search);
    conditions.push(
      '(' +
        columns
          .map(
            (_, i) =>
              'instr(lower(coalesce(CAST(' +
              field(i) +
              " AS TEXT), 'NULL')), lower(" +
              term +
              ')) > 0',
          )
          .join(' OR ') +
        ')',
    );
  }
  for (const f of filters) {
    const col = field(f.column);
    // Unary + removes a column's type affinity. IS also compares NULL.
    const exact = (value: Value) => '+' + col + ' COLLATE BINARY IS ' + bind(value);
    if (f.include.length) conditions.push('(' + f.include.map(exact).join(' OR ') + ')');
    if (f.exclude.length) conditions.push('NOT (' + f.exclude.map(exact).join(' OR ') + ')');
    if (f.contains)
      conditions.push(
        'instr(lower(CAST(' + col + ' AS TEXT)), lower(' + bind(f.contains) + ')) > 0',
      );
    if (f.min || f.max) conditions.push('typeof(' + col + ") IN ('integer', 'real')");
    if (f.min) conditions.push(col + ' >= CAST(' + bind(f.min) + ' AS NUMERIC)');
    if (f.max) conditions.push(col + ' <= CAST(' + bind(f.max) + ' AS NUMERIC)');
  }
  const order = lens
    .order()
    .map((s) => field(s.column) + ' COLLATE BINARY ' + (s.direction === 1 ? 'ASC' : 'DESC'));
  return {
    sql: [
      ...(search || filters.some((f) => f.contains)
        ? ['-- SQLite text search uses ASCII case folding and casts raw values to text.']
        : []),
      'SELECT * FROM ' + identifier(name),
      ...(conditions.length ? ['WHERE ' + conditions.join('\n  AND ')] : []),
      ...(order.length ? ['ORDER BY ' + order.join(', ')] : []),
      'LIMIT 10000;',
    ].join('\n'),
    params: params.length ? JSON.stringify(params) : '',
  };
}
