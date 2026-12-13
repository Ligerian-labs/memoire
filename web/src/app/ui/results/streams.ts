import { Component, computed, input, signal } from '@angular/core';
import { Column } from '../../api/memoire';
import { flow, suggestedAxes } from './flow';
import { Lens, Row, Filter } from './lens';

@Component({
  selector: 'app-streams',
  templateUrl: './streams.html',
  styleUrl: './streams.css',
})
export class Streams {
  readonly max = Math.max;
  readonly lens = input.required<Lens>();
  readonly fields = input.required<Column[]>();
  readonly rows = input.required<Row[]>();
  readonly live = input.required<Set<number>>();
  readonly axes = computed(() => this.lens().axes() ?? suggestedAxes(this.fields(), this.rows()));
  readonly model = computed(() => flow(this.rows(), this.axes(), this.live()));
  readonly hot = signal<number | null>(null);
  readonly preview = computed(() => this.model().paths[this.hot() ?? -1]);
  change(i: number, column: number) {
    this.hot.set(null);
    const axes = this.axes();
    this.lens().axes.set(axes.map((c, j) => (i === j ? column : c === column ? axes[i] : c)));
  }
  pick(groups: { filter: Filter }[]) {
    for (const group of groups) this.lens().setFilter(group.filter);
  }
}
