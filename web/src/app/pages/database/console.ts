import {
  Component,
  ElementRef,
  afterRenderEffect,
  computed,
  inject,
  signal,
  viewChild,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import { ApiError } from '../../api/http';
import { cell, parseParams, ParamsError } from '../../api/values';
import { describe } from '../../messages';
import { splitStatements } from '../../sql/split';
import { Grid } from '../../ui/grid';
import { Icon } from '../../ui/icon';
import { Modal } from '../../ui/modal';
import { Lens } from '../../ui/results/lens';
import { download } from '../../ui/results/export';
import { DatabaseContext } from './context';
import { Editor } from './editor';
import { Saved, Sheet } from './workbook';

@Component({
  selector: 'app-console',
  imports: [FormsModule, Grid, Icon, Editor, Modal],
  templateUrl: './console.html',
  styleUrl: './console.css',
})
export class Console {
  readonly ctx = inject(DatabaseContext);
  readonly book = this.ctx.book;
  readonly active = computed(() => this.book().active());
  readonly editor = viewChild(Editor);
  private readonly strip = viewChild.required<ElementRef<HTMLElement>>('strip');
  readonly dialog = signal<'Save query' | 'Library' | 'Close query' | null>(null);
  readonly closing = signal<Sheet | null>(null);
  readonly cell = cell;
  title = '';
  readonly demo = `-- Synthetic example. Pick a ribbon in Flow, then compare the matches.
WITH RECURSIVE runs(id) AS (
  VALUES (1) UNION ALL SELECT id + 1 FROM runs WHERE id < 240
)
SELECT CASE id % 4 WHEN 0 THEN 'Scout' WHEN 1 THEN 'Pilot'
         WHEN 2 THEN 'Atlas' ELSE 'Vega' END AS agent,
       CASE id % 7 WHEN 0 THEN 'pitfall' WHEN 1 THEN 'procedure'
         WHEN 2 THEN 'decision' ELSE 'fact' END AS kind,
       CASE WHEN id % 8 = 0 THEN 'disputed' WHEN id % 5 < 3
         THEN 'confirmed' ELSE 'inferred' END AS status,
       (id * 17) % 93 + 4 AS latency_ms, id
FROM runs;`;
  readonly examples = [
    { label: 'Explore flows', sql: this.demo },
    {
      label: 'List tables',
      sql: "SELECT name, type FROM sqlite_schema WHERE type IN ('table', 'view') ORDER BY name;",
    },
    {
      label: 'Try a melody',
      sql: `-- Run, then open Explore and enable sound to play the rows.
WITH melody(semitones, note) AS (VALUES
  (0,'C'), (4,'E'), (7,'G'), (9,'A'), (12,'C'),
  (7,'G'), (4,'E'), (2,'D'), (5,'F'), (9,'A'), (7,'G'), (0,'C')
)
SELECT * FROM melody;`,
    },
  ];
  readonly recall = `SELECT status, kind, author_agent, title, id, scope, updated_at
FROM memoire_memory_memories
WHERE status IN ('inferred', 'confirmed', 'disputed')
ORDER BY updated_at DESC
LIMIT 1000;`;

  constructor() {
    afterRenderEffect(() => {
      const strip = this.strip().nativeElement;
      const tab = strip.children[this.book().tabs().indexOf(this.active())];
      if (!tab) return;
      const { left, right } = tab.getBoundingClientRect();
      const bounds = strip.getBoundingClientRect();
      if (left < bounds.left) strip.scrollLeft += left - bounds.left;
      else if (right > bounds.right) strip.scrollLeft += right - bounds.right;
    });
  }
  library(which: 'Save query' | 'Library') {
    this.title = this.active().title;
    this.book().load(this.ctx.saveKey());
    this.dialog.set(which);
  }
  save() {
    const book = this.book();
    if (!this.title.trim()) return;
    if (
      book.store(this.ctx.saveKey(), [
        { title: this.title.trim(), sql: this.active().sql() },
        ...book.saved(),
      ])
    )
      this.dialog.set(null);
  }
  forget(item: Saved) {
    const book = this.book();
    book.store(
      this.ctx.saveKey(),
      book.saved().filter((v) => v !== item),
    );
  }
  restore(item: Saved) {
    this.book().open(item.sql, item.title);
    this.dialog.set(null);
  }
  close(tab: Sheet) {
    if (!tab.sql() && !tab.params) return this.book().close(tab);
    this.closing.set(tab);
    this.dialog.set('Close query');
  }
  async format() {
    const tab = this.active(),
      before = tab.sql();
    try {
      const { formatDialect, sqlite } = await import('sql-formatter');
      if (tab !== this.active() || tab.sql() !== before) return;
      this.editor()?.replace(formatDialect(before, { dialect: sqlite, keywordCase: 'upper' }));
    } catch {
      tab.error.set('The formatter could not parse this SQL. The draft is unchanged.');
    }
  }
  download() {
    download('query.sql', this.active().sql(), 'application/sql');
  }
  async upload(input: HTMLInputElement) {
    const file = input.files?.[0],
      book = this.book();
    input.value = '';
    if (!file) return;
    try {
      if (file.size > 1024 * 1024) throw new Error();
      book.open(await file.text(), file.name);
      this.dialog.set(null);
    } catch {
      book.storageError.set('Select a readable SQL file of up to 1 MiB.');
    }
  }

  async run(plan = false): Promise<void> {
    const book = this.book(),
      tab = book.active();
    const text = this.editor()?.selection() || tab.sql();
    const statements = splitStatements(text);
    if (!statements.length || tab.running()) return;
    tab.error.set('');
    tab.failedSql.set('');
    let params;
    try {
      params = parseParams(tab.params);
    } catch (error) {
      tab.error.set(error instanceof ParamsError ? error.message : String(error));
      return;
    }
    if ((params !== undefined || plan) && statements.length !== 1) {
      tab.error.set('Select one statement to use parameters or explain a query.');
      return;
    }
    if (!Number.isInteger(tab.timeout) || tab.timeout < 1 || tab.timeout > 30000) {
      tab.error.set('Set a timeout between 1 and 30,000 milliseconds.');
      return;
    }
    if (plan) statements[0] = 'EXPLAIN QUERY PLAN ' + statements[0];
    const mode = plan ? 'read' : tab.mode();
    const controller = mode === 'read' ? new AbortController() : null;
    tab.read.set(controller);
    tab.running.set(true);
    tab.lastRun.set(null);
    const started = performance.now();
    try {
      const answer = await this.ctx.memoire.query(
        this.ctx.name(),
        {
          mode,
          transaction: tab.transaction,
          timeout_ms: tab.timeout,
          statements: statements.map((sql) => ({ sql })),
        },
        params === undefined ? undefined : tab.params,
        controller?.signal,
      );
      const ms = Math.round(performance.now() - started);
      const results = answer.results.map((r) => ({ ...r, lens: new Lens() }));
      if (!plan && text === this.demo && results[0]) {
        results[0].lens.flow.set(true);
        results[0].lens.profiles.set(false);
      }
      tab.lastRun.set({ statements, results, mode, ms });
      book.record({ title: mode + ' · ' + ms + ' ms', sql: statements.join('\n') });
    } catch (error) {
      tab.error.set(
        controller?.signal.aborted
          ? 'Stopped waiting. SQLite may continue until the deadline.'
          : describe(error),
      );
      const failed = error instanceof ApiError ? error.sql : null;
      if (failed) tab.failedSql.set(statements[failed.statement] ?? '');
    } finally {
      if (mode === 'write' && book === this.book()) await this.ctx.refresh();
      tab.read.set(null);
      tab.running.set(false);
    }
  }
}
