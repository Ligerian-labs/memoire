import { Component, input, model, output } from '@angular/core';

@Component({
  selector: 'app-pitch-strip',
  template: `
    <label
      >Pitch column
      <select #pitch [value]="column()" (change)="column.set(+pitch.value)">
        @for (c of numeric(); track c.i) {
          <option [value]="c.i">{{ c.name }}</option>
        }
      </select>
    </label>
    <div class="strip">
      @for (dot of dots(); track $index) {
        <button
          type="button"
          [attr.aria-label]="'Play row ' + numberAt(dot.index)"
          [title]="'Row ' + numberAt(dot.index)"
          [attr.aria-pressed]="index() === dot.index"
          (click)="picked.emit(dot.index)"
        >
          <span [style.height.%]="dot.pitch === null ? 2 : 10 + dot.pitch * 7.5"></span>
        </button>
      }
    </div>
    <small
      >Rows {{ numberAt(dots()[0].index) }}–{{ numberAt(dots()[dots().length - 1].index) }} · Higher
      values play higher notes.</small
    >
  `,
  styles: `
    :host {
      display: grid;
      gap: 10px;
      padding-bottom: 10px;
    }
    label {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 8px;
      font-size: 13px;
      color: var(--ink-2);
    }
    select {
      height: 34px;
      font: 11px var(--mono);
      max-width: 60%;
    }
    .strip {
      display: flex;
      height: 70px;
      gap: 2px;
      background: repeating-linear-gradient(0deg, #ffffff12 0 1px, transparent 1px 25%);
    }
    button {
      flex: 1;
      display: flex;
      align-items: flex-end;
      justify-content: center;
      min-width: 0;
      background: none;
      border: 0;
      padding: 0;
    }
    span {
      width: 80%;
      background: #687d4d;
      border-radius: 4px 4px 0 0;
      transition:
        height 0.25s,
        background 0.2s;
    }
    button:hover span,
    button[aria-pressed='true'] span {
      background: var(--accent);
      box-shadow: 0 0 15px #aeff3044;
    }
    small {
      color: var(--ink-3);
    }
    @media (max-width: 720px) {
      .strip {
        height: 42px;
      }
    }
  `,
})
export class PitchStrip {
  readonly numeric = input.required<{ name: string; i: number }[]>();
  readonly column = model.required<number>();
  readonly index = input.required<number>();
  readonly numbers = input<number[]>();
  numberAt(index: number) {
    return this.numbers()?.[index] ?? index + this.offset() + 1;
  }
  readonly offset = input.required<number>();
  readonly dots = input.required<{ index: number; pitch: number | null }[]>();
  readonly picked = output<number>();
}
