import { Component, computed, input, linkedSignal } from '@angular/core';
import { Column } from '../../api/memoire';
import { bands, distribution, label, Lens, Row } from './lens';
import { Icon } from '../icon';

@Component({
  selector: 'app-profiles',
  imports: [Icon],
  templateUrl: './profiles.html',
  styleUrl: './profiles.css',
})
export class Profiles {
  readonly lens = input.required<Lens>();
  readonly fields = input.required<Column[]>();
  readonly rows = input.required<Row[]>();
  readonly live = input.required<Set<number>>();
  readonly pinned = input.required<Set<number>>();
  readonly start = linkedSignal(() => {
    this.rows();
    return 0;
  });

  // A wide SELECT * only needs the four profiles currently in view.
  readonly cards = computed(() =>
    this.fields()
      .slice(this.start(), this.start() + 4)
      .map((field, i) => {
        const column = i + this.start();
        const buckets = distribution(this.rows(), this.live(), this.pinned(), column);
        const count = this.live().size;
        const pinned = this.pinned().size;
        const numeric = bands(buckets);
        const isNumeric =
          numeric.length >= 4 &&
          numeric.reduce((sum, b) => sum + b.total, 0) === this.rows().length;
        const groups = isNumeric ? numeric : buckets;
        const bars = groups.map((b) => ({
          ...b,
          now: count ? (100 * b.live) / count : 0,
          then: pinned ? (100 * b.pinned) / pinned : 0,
        }));
        const peak = Math.max(1, ...bars.map((b) => Math.max(b.now, b.then)));
        const top =
          pinned && count
            ? bars.sort((a, b) => Math.abs(b.now - b.then) - Math.abs(a.now - a.then))
            : bars.sort((a, b) => b.live - a.live);
        return {
          column,
          name: field.name,
          distinct: buckets.length,
          peak,
          bars: top.slice(0, 3).map((b) => ({
            ...b,
            name: 'value' in b ? label(b.value) : b.min === b.max ? b.min : b.min + ' – ' + b.max,
            delta: Math.round((b.now - b.then) * 10) / 10,
          })),
        };
      }),
  );
}
