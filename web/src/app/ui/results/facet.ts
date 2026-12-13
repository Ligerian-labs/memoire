import { Component, computed, input, linkedSignal, signal } from '@angular/core';
import { Column } from '../../api/memoire';
import { Icon } from '../icon';
import { Lens, Row, distribution, label, has, bands, validRange, emptyFilter } from './lens';

@Component({
  selector: 'app-facet',
  imports: [Icon],
  templateUrl: './facet.html',
  styleUrl: './facet.css',
})
export class Facet {
  readonly lens = input.required<Lens>();
  readonly column = input.required<number>();
  readonly fields = input.required<Column[]>();
  readonly rows = input.required<Row[]>();
  readonly live = input.required<Set<number>>();
  readonly pinned = input.required<Set<number>>();
  readonly filter = computed(() => this.lens().filter(this.column()));
  readonly buckets = computed(() =>
    distribution(this.rows(), this.live(), this.pinned(), this.column()),
  );
  readonly ranges = computed(() => bands(this.buckets()));
  readonly peak = computed(() => Math.max(...this.ranges().map((b) => b.total), 1));
  readonly find = linkedSignal(() => {
    this.column();
    return '';
  });
  readonly limit = linkedSignal(() => {
    this.find();
    this.column();
    return 40;
  });
  readonly options = computed(() => {
    const term = this.find().toLowerCase();
    return this.buckets().filter((b) => label(b.value).toLowerCase().includes(term));
  });
  readonly bounds = linkedSignal(() => ({ min: this.filter().min, max: this.filter().max }));
  readonly invalid = computed(() => !validRange({ ...this.filter(), ...this.bounds() }));
  readonly anchor = signal<number | null>(null);
  readonly end = signal(0);
  readonly label = label;
  readonly has = has;
  updateBound(which: 'min' | 'max', text: string) {
    this.bounds.update((b) => ({ ...b, [which]: text }));
    if (!this.invalid()) this.lens().setFilter({ ...this.filter(), ...this.bounds() });
  }
  brush(from: number, to: number) {
    const range = this.ranges();
    this.lens().setFilter({
      ...this.filter(),
      min: range[Math.min(from, to)].min,
      max: range[Math.max(from, to)].max,
    });
  }
  start(event: PointerEvent, index: number) {
    if (event.button !== 0) return;
    this.anchor.set(index);
    this.end.set(index);
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  }
  move(event: PointerEvent) {
    if (this.anchor() === null) return;
    const box = (event.currentTarget as HTMLElement).getBoundingClientRect();
    const n = this.ranges().length;
    this.end.set(
      Math.max(0, Math.min(n - 1, Math.floor(((event.clientX - box.left) * n) / box.width))),
    );
  }
  finish() {
    const start = this.anchor();
    if (start !== null) this.brush(start, this.end());
    this.anchor.set(null);
  }
  brushing(index: number) {
    const a = this.anchor();
    return a !== null && index >= Math.min(a, this.end()) && index <= Math.max(a, this.end());
  }
  reset() {
    this.lens().setFilter(emptyFilter(this.column()));
    this.find.set('');
  }
}
