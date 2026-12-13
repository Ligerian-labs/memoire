import { signal } from '@angular/core';
import { Mode, StatementResult } from '../../api/memoire';
import { Lens } from '../../ui/results/lens';
import type { EditorSession } from './editor';

export interface ConsoleRun {
  statements: string[];
  results: (StatementResult & { lens: Lens })[];
  mode: Mode;
  ms: number;
}

export class Sheet {
  readonly editor: EditorSession = {};
  readonly sql = signal('');
  readonly mode = signal<Mode>('read');
  readonly lastRun = signal<ConsoleRun | null>(null);
  readonly error = signal('');
  readonly failedSql = signal('');
  readonly running = signal(false);
  readonly read = signal<AbortController | null>(null);
  transaction = false;
  timeout = 5000;
  params = '';
  showParams = false;
  constructor(
    readonly title: string,
    sql: string,
    params: string,
  ) {
    this.sql.set(sql);
    this.params = params;
    this.showParams = !!params;
  }
}

export interface Saved {
  title: string;
  sql: string;
}
export class Workbook {
  private count = 1;
  readonly active = signal(new Sheet('Query 1', '', ''));
  readonly tabs = signal([this.active()]);
  readonly history = signal<Saved[]>([]);
  readonly saved = signal<Saved[]>([]);
  readonly storageError = signal('');

  open(sql = '', title = '', params = '') {
    const tab = new Sheet(title || 'Query ' + ++this.count, sql, params);
    this.tabs.update((t) => [...t, tab]);
    this.active.set(tab);
  }
  close(tab: Sheet) {
    if (tab.running()) return;
    const i = this.tabs().indexOf(tab);
    this.tabs.update((t) => t.filter((other) => other !== tab));
    if (!this.tabs().length) this.open();
    else if (this.active() === tab) this.active.set(this.tabs()[Math.max(0, i - 1)]);
  }
  record(entry: Saved) {
    this.history.update((entries) => [entry, ...entries].slice(0, 30));
  }
  load(key: string) {
    this.saved.set([]);
    try {
      const items: unknown = JSON.parse(localStorage.getItem(key) ?? '[]');
      if (
        !Array.isArray(items) ||
        items.some((v) => !v || typeof v.title !== 'string' || typeof v.sql !== 'string')
      )
        throw new Error();
      this.saved.set(items);
      this.storageError.set('');
    } catch {
      this.storageError.set('Cannot read saved queries in this browser.');
    }
  }
  store(key: string, items: Saved[]) {
    try {
      localStorage.setItem(key, JSON.stringify(items));
      this.saved.set(items);
      this.storageError.set('');
      return true;
    } catch {
      this.storageError.set(
        'Cannot save queries in this browser. Check storage permissions and available space.',
      );
      return false;
    }
  }
}
