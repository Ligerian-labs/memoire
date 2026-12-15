import { Component, computed, inject, input, resource, signal } from '@angular/core';
import { Memory } from '../../../api/memory';
import { describe } from '../../../messages';
import { Icon } from '../../../ui/icon';
import { DatabaseContext } from '../context';

@Component({
  selector: 'app-memory-trial',
  imports: [Icon],
  template: `
    <form (submit)="search(words.value); $event.preventDefault()">
      <input
        #words
        type="search"
        aria-label="Search all projects in this database"
        [value]="suggestion()"
        placeholder="Try a word from the note"
        required
        pattern=".*[^ ].*"
        (input)="query.set('')"
        (keydown.arrowleft)="$event.stopPropagation()"
        (keydown.arrowright)="$event.stopPropagation()"
      />
      <button class="btn small" [disabled]="result.isLoading()">
        <app-icon name="search" />Try search
      </button>
    </form>
    <p role="status">
      @if (result.error(); as error) {
        {{ describe(error) }}
      } @else if (result.isLoading()) {
        Searching this database…
      } @else if (result.hasValue()) {
        @let match = result.value();
        @if (match.rank === 1) {
          <strong>This memory came up first.</strong>
        } @else if (match.rank > 1) {
          <strong>This memory was result {{ match.rank }}.</strong>
        } @else if (!match.count) {
          No matches. Try a word from the note.
        } @else if (match.count === 100) {
          This memory wasn’t in the first 100 results.
        } @else {
          Other notes matched. Try a different word to find this one.
        }
      } @else {
        Would this note come up? Try a search across all projects in this database.
      }
    </p>
  `,
  styles: `
    :host {
      display: block;
    }
    :host form {
      display: flex;
      padding: 0;
      gap: 8px;
      align-items: center;
    }
    input {
      flex: 1;
      width: 0;
      min-width: 0;
      height: 36px;
      padding: 0 10px;
      font: 16px var(--sans);
      color: var(--ink);
      background: var(--sunken);
      border: 1px solid var(--rule-strong);
      border-radius: 9px;
    }
    button {
      height: 36px;
      color: var(--accent);
    }
    p {
      margin: 6px 0;
      font-size: 13px;
      color: var(--ink-2);
    }
    strong {
      color: var(--accent);
      font-weight: 550;
    }
  `,
})
export class MemoryTrial {
  private readonly ctx = inject(DatabaseContext);
  readonly note = input.required<Memory>();
  readonly describe = describe;
  readonly suggestion = computed(() => {
    const words = this.note().title.match(/[\p{L}\p{N}]+/gu) ?? [];
    return words.find((word) => word.length >= 4) ?? words[0] ?? '';
  });
  readonly query = signal('');
  readonly result = resource({
    params: () => this.query() || undefined,
    loader: async ({ params: query, abortSignal }) => {
      const filters = { query, scope: '', kind: '', tag: '', status: '' };
      const { memories } = await this.ctx.memoire.recall(this.ctx.name(), filters, abortSignal);
      const rank = memories.findIndex((m) => m.id === this.note().id) + 1;
      return { rank, count: memories.length };
    },
  });
  search(words: string) {
    const query = words.trim();
    if (query === this.query()) this.result.reload();
    else this.query.set(query);
  }
}
