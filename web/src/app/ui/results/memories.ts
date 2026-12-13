import { Column } from '../../api/memoire';
import { Value } from '../../api/values';
import { Row } from './lens';

export function memoryId(value: Value): value is string {
  return typeof value === 'string' && /^mem_[0-9A-HJKMNP-TV-Z]{26}$/i.test(value);
}

export interface Hit {
  id: string;
  title: string;
  row: number;
}

// Keep the user's SQL ordering. Transfer only references and a short label,
// never all the data in the result. Repeated links share a single entry.
export function references(columns: Column[], rows: Row[], offset: number): Hit[] {
  const hits = new Map<string, Hit>();
  const title = columns.findIndex((c) => c.name.toLowerCase() === 'title');
  for (const row of rows) {
    const text = row.values[title];
    for (const value of row.values) {
      if (!memoryId(value)) continue;
      const id = 'mem_' + value.slice(4).toUpperCase();
      if (!hits.has(id))
        hits.set(id, {
          id,
          row: offset + row.index + 1,
          title: typeof text === 'string' ? text.slice(0, 120) : '',
        });
    }
  }
  return [...hits.values()];
}
