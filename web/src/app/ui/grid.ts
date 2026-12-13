import { Hit, memoryId, references } from './results/memories';
import { NgTemplateOutlet } from '@angular/common';
import { Modal } from './modal';
import { Streams } from './results/streams';
import { Component, computed, input, linkedSignal, output } from '@angular/core';
import { RouterLink } from '@angular/router';
import { RowExplorer } from './row-explorer';
import { Icon } from './icon';
import { Column } from '../api/memoire';
import { Value, cell } from '../api/values';
import { Lens, biggestShift, description, emptyFilter, selectRows } from './results/lens';
import { download, serialize } from './results/export';
import { Facet } from './results/facet';
import { Profiles } from './results/profiles';

@Component({
  selector: 'app-grid',
  imports: [RowExplorer, Icon, RouterLink, Facet, Profiles, Streams, Modal, NgTemplateOutlet],
  templateUrl: './grid.html',
  styleUrl: './grid.css',
})
export class Grid {
  readonly expanded = linkedSignal(() => {
    this.rows();
    return false;
  });
  readonly columns = input.required<Column[]>();
  readonly rows = input.required<Value[][]>();
  readonly offset = input(0);
  readonly maxHeight = input('none');
  readonly table = input('');
  readonly memory = input('');
  readonly savedLens = input<Lens>();
  readonly cohort = output<Hit[]>();
  readonly hits = computed(() =>
    this.memory() ? references(this.columns(), this.matches(), this.offset()) : [],
  );
  readonly queryTable = output<Lens>();
  readonly lens = linkedSignal(() => {
    this.rows();
    return this.savedLens() ?? new Lens();
  });
  readonly chooser = linkedSignal(() => {
    this.rows();
    return false;
  });
  readonly shown = computed(() => this.headers().filter((h) => !this.lens().hidden().has(h.index)));
  readonly description = description;
  readonly empty = emptyFilter;
  readonly all = computed(() => this.rows().map((values, index) => ({ values, index })));
  readonly matches = computed(() =>
    selectRows(this.all(), this.lens().criteria(), this.lens().order()),
  );
  readonly live = computed(() => new Set(this.matches().map((r) => r.index)));
  readonly pinned = computed(() => {
    const pin = this.lens().pin();
    return new Set(pin ? selectRows(this.all(), pin).map((r) => r.index) : []);
  });
  readonly shift = computed(() => {
    const pin = this.lens().pin();
    if (!pin) return null;
    const excluded = new Set(
      [...pin.filters, ...this.lens().criteria().filters].map((f) => f.column),
    );
    return biggestShift(this.all(), this.live(), this.pinned(), excluded);
  });
  readonly filtered = computed(
    () => !!(this.lens().criteria().search || this.lens().criteria().filters.length),
  );
  readonly pageSize = computed(() =>
    Math.max(1, Math.min(200, Math.floor(6000 / this.columns().length))),
  );
  readonly start = linkedSignal(() => {
    this.matches();
    return 0;
  });
  readonly visible = computed(() =>
    this.matches()
      .slice(this.start(), this.start() + this.pageSize())
      .map((row) => ({
        number: row.index + 1 + this.offset(),
        cells: this.shown().map(({ index }) => {
          const v = row.values[index];
          return { ...cell(v), index, memory: !!this.memory() && memoryId(v) };
        }),
      })),
  );
  readonly headers = computed(() =>
    this.columns().map((col, i) => {
      const order = this.lens().order();
      const pos = order.findIndex((s) => s.column === i);
      return {
        ...col,
        index: i,
        sort:
          pos === -1
            ? ''
            : (order[pos].direction === 1 ? '↑' : '↓') + (order.length > 1 ? pos + 1 : ''),
        filtered: this.lens()
          .criteria()
          .filters.some((f) => f.column === i),
      };
    }),
  );
  readonly exploring = linkedSignal<{ index: number; trigger: HTMLElement } | null>(() => {
    this.matches();
    return null;
  });
  readonly values = computed(() => this.matches().map((r) => r.values));
  readonly numbers = computed(() => this.matches().map((r) => r.index + 1 + this.offset()));

  search(text: string) {
    this.lens().criteria.update((c) => ({ ...c, search: text }));
  }
  explore(index: number, event: MouseEvent) {
    this.exploring.set({ index, trigger: event.currentTarget as HTMLElement });
  }
  dismiss() {
    const current = this.exploring();
    this.exploring.set(null);
    current?.trigger.focus({ preventScroll: true });
  }
  export(format: 'csv' | 'json') {
    const shown = this.shown();
    const columns = shown.map((h) => this.columns()[h.index]);
    const rows = this.matches().map((r) => ({
      index: r.index,
      values: shown.map((h) => r.values[h.index]),
    }));
    download(
      'memoire-results.' + format,
      serialize(columns, rows, format),
      format === 'csv' ? 'text/csv' : 'application/json',
    );
  }
}
