import { Component, computed, input, linkedSignal } from '@angular/core';
import { RowExplorer } from './row-explorer';
import { Icon } from './icon';
import { Column } from '../api/memoire';
import { Cell, Value, cell } from '../api/values';

/** A read-only result grid: typed headers, one mono cell per value, a row number gutter. */
@Component({
  selector: 'app-grid',
  imports: [RowExplorer, Icon],
  styles: `
    button {
      display: inline-flex;
      align-items: center;
      justify-content: center;
      gap: 6px;
      padding: 0;
      min-height: 28px;
      min-width: 30px;
      border: 0;
      background: none;
      color: var(--accent);
    }
    td button {
      color: var(--ink-3);
    }
    button:hover {
      color: var(--accent);
      text-decoration: underline;
    }
    .grid .rownum {
      padding-inline: 8px;
    }
    app-icon {
      font-size: 17px;
    }
  `,
  host: { style: 'display: block; min-width: 0' },
  template: `
    <div class="table-wrap" [style.max-height]="maxHeight()">
      <table class="data grid">
        <thead>
          <tr>
            <th class="rownum" scope="col">
              @if (rows().length) {
                <button type="button" (click)="explore(0, $event)" aria-label="Explore rows">
                  <app-icon name="orbit" />Explore
                </button>
              } @else {
                #
              }
            </th>
            @for (column of columns(); track $index) {
              <th scope="col">
                {{ column.name }}
                @if (column.decltype) {
                  <span class="type">{{ column.decltype }}</span>
                }
              </th>
            }
          </tr>
        </thead>
        <tbody>
          @for (row of cells(); track $index; let i = $index) {
            <tr>
              <td class="rownum">
                <button
                  type="button"
                  [attr.aria-label]="'Explore row ' + (offset() + i + 1)"
                  (click)="explore(i, $event)"
                  tabindex="-1"
                >
                  {{ offset() + i + 1 }}
                </button>
              </td>
              @for (value of row; track $index) {
                <td [class]="'v-' + value.kind" [attr.title]="value.title ?? null">
                  {{ value.text }}
                </td>
              }
            </tr>
          }
        </tbody>
      </table>
    </div>
    @if (exploring(); as current) {
      <app-row-explorer
        [columns]="columns()"
        [rows]="rows()"
        [offset]="offset()"
        [start]="current.index"
        (closed)="dismiss()"
      />
    }
  `,
})
export class Grid {
  // A refresh or a new result must invalidate a selection in the old rows.
  readonly exploring = linkedSignal<{ index: number; trigger: HTMLElement } | null>(() => {
    this.rows();
    return null;
  });
  explore(index: number, event: MouseEvent) {
    this.exploring.set({ index, trigger: event.currentTarget as HTMLElement });
  }
  dismiss() {
    const current = this.exploring();
    this.exploring.set(null);
    current?.trigger.focus({ preventScroll: true });
  }
  readonly columns = input.required<Column[]>();
  readonly rows = input.required<Value[][]>();
  readonly offset = input(0);
  readonly maxHeight = input('none');
  readonly cells = computed<Cell[][]>(() => this.rows().map((row) => row.map(cell)));
}
