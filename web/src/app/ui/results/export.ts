import { Column } from '../../api/memoire';
import { plain } from '../../api/values';
import { Row } from './lens';

// Use an array per row so duplicate names and the gateway's tagged values survive.
export function serialize(columns: Column[], rows: Row[], format: 'csv' | 'json') {
  if (format === 'json')
    return JSON.stringify({ columns, rows: rows.map((r) => r.values) }, null, 2);
  const quote = (text: string, protect = true) => {
    const prefix = protect && /^(?:\s*[=+@-]|[\t\r\n])/.test(text) ? "'" : '';
    return '"' + prefix + text.replaceAll('"', '""') + '"';
  };
  return [
    columns.map((c) => quote(c.name)).join(','),
    ...rows.map((row) =>
      row.values.map((v) => (v === null ? '' : quote(plain(v), typeof v === 'string'))).join(','),
    ),
  ].join('\r\n');
}

export function download(filename: string, text: string, type: string) {
  const link = document.createElement('a');
  const url = URL.createObjectURL(new Blob([text], { type: type + ';charset=utf-8' }));
  link.href = url;
  link.download = filename;
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
