import { Component, computed, inject, input, linkedSignal, resource, signal } from '@angular/core';
import { Router } from '@angular/router';
import { FormsModule } from '@angular/forms';
import { GraphNode, Recall } from '../../../api/memory';
import { describe } from '../../../messages';
import { Icon } from '../../../ui/icon';
import { GameSettings } from '../../../ui/game-controls';
import { memoryId } from '../../../ui/results/memories';
import { DatabaseContext } from '../context';
import { Activity } from './activity';
import { Constellation } from './constellation';
import { Inspector } from './inspector';

const blank: Recall = { query: '', scope: '', status: '', kind: '', tag: '' };

@Component({
  selector: 'app-atlas',
  imports: [FormsModule, Icon, Constellation, Inspector, Activity],
  templateUrl: './atlas.html',
  styleUrl: './atlas.css',
})
export class Atlas {
  readonly ctx = inject(DatabaseContext);
  private readonly router = inject(Router);
  private readonly game = inject(GameSettings);
  readonly id = input<string>();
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
  form = { ...blank };
  readonly kinds = ['fact', 'decision', 'pitfall', 'procedure', 'preference', 'handoff'];
  readonly statuses = ['confirmed', 'inferred', 'disputed', 'superseded'];
  readonly criteria = signal<Recall>(blank);
  readonly recall = resource({
    params: () => (this.ctx.memory() ? this.criteria() : undefined),
    loader: ({ params, abortSignal }) =>
      this.ctx.memoire.recall(this.ctx.name(), params, abortSignal),
  });
  readonly hits = computed(() => (this.recall.hasValue() ? this.recall.value().memories : []));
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
  readonly picked = linkedSignal(() => this.id());
  readonly focus = computed(() =>
    this.ctx.memory() ? this.picked() || this.shown()[0]?.id : undefined,
  );
  readonly trail = signal<string[]>([]);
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
  search() {
    this.source.set('recall');
    this.revision.set(null);
    this.agent.set('');
    this.trail.set([]);
    this.picked.set(undefined);
    this.criteria.set({
      ...this.form,
      query: this.form.query.trim(),
      scope: this.form.scope.trim(),
      tag: this.form.tag.trim(),
    });
  }
  reset() {
    this.form = { ...blank };
    this.search();
  }
  tag(name: string) {
    this.form = { ...blank, tag: name };
    this.search();
  }
  selectAgent(name: string) {
    this.revision.set(null);
    this.agent.set(name);
    this.picked.set(undefined);
    this.trail.set([]);
  }
  visit(id: string, rev: number | null = null) {
    this.revision.set(rev);
    const old = this.focus();
    if (old === id) return;
    if (old) this.trail.update((t) => [...t.slice(-39), old]);
    this.picked.set(id);
    this.game.chime(id.startsWith('mem_') ? 493.88 : 369.99);
  }
  back() {
    const prev = this.trail().at(-1);
    if (prev) {
      this.trail.update((t) => t.slice(0, -1));
      this.revision.set(null);
      this.picked.set(prev);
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
