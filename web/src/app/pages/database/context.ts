import { OnDestroy, Injectable, computed, inject, signal } from '@angular/core';
import { Api } from '../../api/api';
import { Database, Schema } from '../../api/memoire';
import { describe } from '../../messages';
import { SessionStore } from '../../session';
import { Hit } from '../../ui/results/memories';
import { groupSchema } from './groups';
import { Workbook } from './workbook';

/** State shared by one database's tabs; provided by DatabasePage, so it lives while the page does. */
@Injectable()
export class DatabaseContext implements OnDestroy {
  private readonly api = inject(Api);
  private readonly session = inject(SessionStore);
  /** memoire's API bound to the team active when this database opened. */
  memoire = this.api.memoire.forTeam(this.session.teamId());
  readonly name = signal('');
  readonly database = signal<Database | null>(null);
  readonly schema = signal<Schema | null>(null);
  /** The schema's tables split into the application's, the memory store's and FTS5's own. */
  readonly groups = computed(() => {
    const schema = this.schema();
    return schema ? groupSchema(schema) : null;
  });
  readonly error = signal('');
  readonly schemaError = signal('');

  readonly cohort = signal<Hit[]>([]);
  readonly book = signal(new Workbook());
  readonly saveKey = computed(() =>
    JSON.stringify([
      'memoire.queries',
      this.session.user()?.id,
      this.memoire.team,
      this.database()?.id,
    ]),
  );
  readonly memory = computed(() =>
    this.groups()?.memory?.tables.some((t) => t.name === 'memoire_memory_memories')
      ? this.name()
      : '',
  );
  private generation = 0;
  private schemaRequest = 0;

  ngOnDestroy() {
    this.stopReads();
  }

  private stopReads() {
    for (const tab of this.book().tabs()) tab.read()?.abort();
  }

  async open(name: string): Promise<void> {
    if (name === this.name()) return;
    this.memoire = this.api.memoire.forTeam(this.session.teamId());
    this.name.set(name);
    this.database.set(null);
    this.schema.set(null);
    this.stopReads();
    this.book.set(new Workbook());
    this.cohort.set([]);
    this.error.set('');
    this.schemaError.set('');
    await this.refresh();
  }

  async refresh(): Promise<void> {
    const generation = ++this.generation;
    try {
      const db = await this.memoire.get(this.name());
      if (generation !== this.generation) return;
      this.database.set(db);
      this.error.set('');
    } catch (error) {
      if (generation !== this.generation) return;
      this.error.set(describe(error));
    }
    if (this.database()?.state === 'active') await this.refreshSchema();
    else this.schema.set(null);
  }

  async refreshSchema(): Promise<void> {
    const generation = this.generation;
    const request = ++this.schemaRequest;
    const current = () => generation === this.generation && request === this.schemaRequest;
    try {
      const schema = await this.memoire.schema(this.name());
      if (!current()) return;
      this.schema.set(schema);
      this.schemaError.set('');
    } catch (error) {
      if (current()) this.schemaError.set(describe(error));
    }
  }
}
