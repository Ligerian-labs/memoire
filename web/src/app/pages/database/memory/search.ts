import { Component, computed, input, linkedSignal, output, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { Memory, Recall } from '../../../api/memory';
import { Icon } from '../../../ui/icon';
import { statusLabel } from './language';

@Component({
  selector: 'app-memory-search',
  imports: [FormsModule, Icon],
  templateUrl: './search.html',
  styleUrl: './search.css',
})
export class MemorySearch {
  readonly criteria = input.required<Recall>();
  readonly hits = input.required<Memory[]>();
  readonly agent = input.required<string>();
  readonly submitted = output<Recall>();
  readonly filters = signal(false);
  readonly form = linkedSignal(() => ({ ...this.criteria() }));
  readonly statusLabel = statusLabel;
  readonly scopes = computed(() => [...new Set(this.hits().map((m) => m.scope))]);
  readonly tags = computed(() => [...new Set(this.hits().flatMap((m) => m.tags))].sort());
  readonly kinds = ['fact', 'decision', 'pitfall', 'procedure', 'preference', 'handoff'];
  readonly statuses = ['confirmed', 'inferred', 'disputed', 'superseded'];

  readonly activeFilters = computed(() => {
    const { query, status, kind, tag, scope } = this.criteria();
    return [
      query && '“' + query + '”',
      statusLabel(status),
      kind,
      tag && '#' + tag,
      scope,
      this.agent(),
    ].filter(Boolean);
  });
  toggleFilters() {
    this.form.set({ ...this.criteria(), query: this.form().query });
    this.filters.update((v) => !v);
  }
  search() {
    const { query, scope, kind, tag, status } = this.form();
    this.filters.set(false);
    this.submitted.emit({
      query: query.trim(),
      scope: scope.trim(),
      kind: kind.trim(),
      tag: tag.trim(),
      status,
    });
  }
  reset() {
    this.filters.set(false);
    this.submitted.emit({ query: '', scope: '', kind: '', tag: '', status: '' });
  }
}
