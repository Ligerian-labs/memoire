import {
  Component,
  ElementRef,
  viewChild,
  computed,
  inject,
  input,
  linkedSignal,
  resource,
  signal,
} from '@angular/core';
import { Router, RouterLink } from '@angular/router';
import { FormsModule } from '@angular/forms';
import { GraphNode, Recall } from '../../../api/memory';
import { describe } from '../../../messages';
import { Icon } from '../../../ui/icon';
import { GameSettings } from '../../../ui/game-controls';
import { memoryId } from '../../../ui/results/memories';
import { DatabaseContext } from '../context';
import { Activity } from './activity';
import { Constellation } from './constellation';
import { Connections } from './connections';
import { MemoryGuide } from './guide';
import { Inspector } from './inspector';
import { statusLabel, nodeLabel, relationLabel } from './language';
import { MemoryOverview } from './overview';
import { MemorySearch } from './search';

const blank: Recall = { query: '', scope: '', status: '', kind: '', tag: '' };

@Component({
  selector: 'app-atlas',
  imports: [
    FormsModule,
    RouterLink,
    MemoryOverview,
    Icon,
    Constellation,
    Inspector,
    Activity,
    Connections,
    MemoryGuide,
    MemorySearch,
  ],
  templateUrl: './atlas.html',
  styleUrl: './atlas.css',
})
export class Atlas {
  readonly ctx = inject(DatabaseContext);
  private readonly router = inject(Router);
  private readonly game = inject(GameSettings);
  readonly standalone = input(false);
  readonly compact = input(false);
  readonly id = input<string>();
  readonly view = input<string>();
  readonly map = linkedSignal(() => this.view() === 'map');
  readonly detail = linkedSignal(() => !!this.id());
  readonly guide = signal(false);
  readonly statusLabel = statusLabel;
  readonly nodeLabel = nodeLabel;
  readonly relationLabel = relationLabel;
  private readonly reader = viewChild<ElementRef<HTMLElement>>('reader');
  private readonly list = viewChild<ElementRef<HTMLElement>>('list');
  private returnTo?: HTMLElement;
  readonly source = linkedSignal<'recall' | 'activity' | 'sql'>(() =>
    this.id() && this.ctx.cohort().length ? 'sql' : 'recall',
  );
  readonly revision = signal<number | null>(null);
  readonly hitLimit = signal(100);
  readonly lookup = signal(false);
  readonly lookupText = signal('');
  locate(name: string) {
    if (!name.trim()) return;
    this.visit(name.trim());
    this.lookup.set(false);
    this.lookupText.set('');
  }
  readonly describe = describe;
  readonly criteria = signal<Recall>(blank);
  readonly recall = resource({
    params: () => (this.ctx.memory() ? this.criteria() : undefined),
    loader: ({ params, abortSignal }) =>
      this.ctx.memoire.recall(this.ctx.name(), params, abortSignal),
  });
  readonly hits = computed(() => (this.recall.hasValue() ? this.recall.value().memories : []));
  // The overview counts the original window, even while a narrower query is in flight.
  readonly overview = linkedSignal({
    source: () =>
      this.recall.hasValue() && !Object.values(this.criteria()).some(Boolean)
        ? this.hits()
        : undefined,
    computation: (latest, previous): ReturnType<typeof this.hits> =>
      latest ?? previous?.value ?? [],
  });
  quickFilter(status: string) {
    this.search({ ...blank, status: this.criteria().status === status ? '' : status });
    this.showList();
  }
  readonly agent = signal('');
  readonly agents = computed(() =>
    [
      ...new Set(
        this.hits()
          .map((m) => m.author.agent)
          .filter(Boolean),
      ),
    ].sort(),
  );
  readonly shown = computed(() =>
    this.hits().filter((m) => !this.agent() || this.agent() === m.author.agent),
  );
  readonly filtered = computed(
    () => !!this.agent() || Object.values(this.criteria()).some(Boolean),
  );
  readonly picked = linkedSignal(() => this.id());
  readonly focus = computed(() =>
    this.ctx.memory() ? this.picked() || this.shown()[0]?.id : undefined,
  );
  readonly trail = signal<{ id: string; rev: number | null; map: boolean }[]>([]);
  readonly graph = resource({
    params: () => this.focus(),
    loader: ({ params, abortSignal }) =>
      this.ctx.memoire.neighborhood(this.ctx.name(), params, abortSignal),
  });
  readonly center = computed(() =>
    this.graph.hasValue() ? this.graph.value().nodes[0] : undefined,
  );
  readonly record = resource({
    params: () => {
      const id = this.focus();
      if (id && memoryId(id)) return id;
      const node = this.center();
      return node?.sort === 'memory' ? node.id : undefined;
    },
    loader: ({ params, abortSignal }) =>
      this.ctx.memoire.memory(this.ctx.name(), params, abortSignal),
  });

  readonly origin = signal<GraphNode | null>(null);
  readonly destination = linkedSignal(() => {
    this.focus();
    this.origin();
    return '';
  });
  readonly path = resource({
    params: () => {
      const from = this.origin()?.id,
        to = this.destination();
      return from && to ? { from, to } : undefined;
    },
    loader: ({ params, abortSignal }) =>
      this.ctx.memoire.path(this.ctx.name(), params.from, params.to, abortSignal),
  });
  search(form: Recall) {
    this.detail.set(false);
    // A search can supply the other end of a path. Keep the current view and pin.
    this.lookup.set(false);
    this.lookupText.set('');
    this.source.set('recall');
    this.revision.set(null);
    this.agent.set('');
    this.trail.set([]);
    this.picked.set(undefined);
    this.criteria.set(form);
  }
  tag(name: string) {
    this.returnTo = undefined;
    this.search({ ...blank, tag: name });
    this.showList();
  }
  selectAgent(name: string) {
    this.revision.set(null);
    this.agent.set(name);
    this.picked.set(undefined);
    this.trail.set([]);
  }
  showReader() {
    this.detail.set(true);
    requestAnimationFrame(() => {
      const reader = this.reader()?.nativeElement;
      if (!reader) return;
      reader.focus({ preventScroll: true });
      if (
        reader.getBoundingClientRect().top < 0 ||
        matchMedia('(max-width:760px)').matches ||
        this.map()
      )
        reader.scrollIntoView({ block: 'start' });
    });
  }
  choose(id: string, rev?: number | null) {
    const active = document.activeElement;
    this.returnTo =
      active instanceof HTMLElement && this.list()?.nativeElement.contains(active)
        ? active
        : undefined;
    this.visit(id, rev ?? null, rev === undefined && this.map());
  }
  showList() {
    this.detail.set(false);
    requestAnimationFrame(() => {
      const list = this.list()?.nativeElement;
      const button = this.returnTo?.isConnected
        ? this.returnTo
        : (list?.querySelector<HTMLElement>('.hit.selected') ??
          list?.querySelector<HTMLElement>('button'));
      button?.focus();
      button?.scrollIntoView({ block: 'nearest' });
    });
  }
  switchView(map: boolean) {
    this.map.set(map);
    this.showReader();
  }
  visit(id: string, rev: number | null = null, map = this.map()) {
    const wasMap = this.map();
    this.map.set(map);
    const previous = this.revision();
    this.revision.set(rev);
    this.showReader();
    const old = this.focus();
    if (old === id) return;
    if (old) this.trail.update((t) => [...t.slice(-39), { id: old, rev: previous, map: wasMap }]);
    this.picked.set(id);
    this.game.chime(id.startsWith('mem_') ? 493.88 : 369.99);
  }
  back() {
    const prev = this.trail().at(-1);
    if (prev) {
      this.trail.update((t) => t.slice(0, -1));
      this.revision.set(prev.rev);
      this.picked.set(prev.id);
      this.map.set(prev.map);
      this.showReader();
    }
  }
  openSql() {
    const id =
      this.center()?.id ?? (this.record.hasValue() ? this.record.value().memory.id : undefined);
    if (!id) return;
    const sql = id.startsWith('mem_')
      ? 'SELECT * FROM memoire_memory_memories WHERE id = :id;'
      : 'SELECT src, relation, dst, origin, score, note\nFROM memoire_memory_edges\nWHERE src = :id OR dst = :id\nORDER BY score DESC LIMIT 1000;';
    this.ctx.book().open(sql, 'Memory', JSON.stringify({ id }));
    void this.router.navigate(['/databases', this.ctx.name(), 'console']);
  }
}
