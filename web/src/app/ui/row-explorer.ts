import {
  Component,
  computed,
  effect,
  inject,
  input,
  linkedSignal,
  output,
  signal,
} from '@angular/core';
import { Column } from '../api/memoire';
import { Value, plain } from '../api/values';
import { GameSettings } from './game-controls';
import { Icon } from './icon';
import { Modal } from './modal';
import { PitchStrip } from './pitch-strip';
import { numericRanges, pitch } from './pitch';

// Keep the dots far enough apart for touch, even on a narrow phone.
const SLOTS = 12;

@Component({
  selector: 'app-row-explorer',
  imports: [Modal, Icon, PitchStrip],
  templateUrl: './row-explorer.html',
  styleUrl: './row-explorer.css',
})
export class RowExplorer {
  readonly game = inject(GameSettings);
  readonly columns = input.required<Column[]>();
  readonly rows = input.required<Value[][]>();
  readonly numbers = input<number[]>();
  numberAt(index: number) {
    return this.numbers()?.[index] ?? index + this.offset() + 1;
  }
  readonly offset = input.required<number>();
  readonly start = input.required<number>();
  readonly closed = output<void>();
  readonly index = linkedSignal(this.start);
  readonly last = computed(() => this.rows().length - 1);
  readonly number = computed(() => this.numberAt(this.index()));
  readonly playing = signal(false);
  readonly ranges = computed(() => numericRanges(this.rows()));
  readonly numeric = computed(() =>
    this.columns()
      .map((column, i) => ({ name: column.name, i }))
      .filter((c) => this.ranges().has(c.i)),
  );
  readonly column = linkedSignal(() => this.numeric()[0]?.i ?? -1);

  constructor() {
    effect((cleanup) => {
      if (!this.playing()) return;
      const timer = setInterval(() => {
        if (document.hidden || this.index() === this.last()) {
          this.playing.set(false);
          return;
        }
        this.select(this.index() + 1, true);
      }, 500);
      cleanup(() => clearInterval(timer));
    });
  }

  toggle() {
    this.playing.update((on) => !on);
    if (this.playing()) this.select(this.index() === this.last() ? 0 : this.index(), true);
  }

  note(index: number) {
    const column = this.column();
    return pitch(this.rows()[index][column], this.ranges().get(column));
  }

  readonly dots = computed(() => {
    const first = Math.floor(this.index() / SLOTS) * SLOTS;
    const count = Math.min(this.rows().length - first, SLOTS);
    return Array.from({ length: count }, (_, i) => ({
      index: first + i,
      angle: (i * 360) / count,
      pitch: this.note(first + i),
    }));
  });
  readonly fields = computed(() =>
    this.rows()[this.index()].map((value, i) => ({
      name: this.columns()[i].name,
      type: fieldType(value),
      text: value === null ? 'NULL' : plain(value),
    })),
  );
  readonly feedback = signal('');
  private copyId = 0;

  select(index: number, playback = false) {
    if (!playback) this.playing.set(false);
    if (index < 0 || index > this.last()) return;
    this.copyId++;
    this.feedback.set('');
    this.index.set(index);
    const semitones = this.note(index);
    if (semitones !== null) this.game.chime(261.63 * 2 ** (semitones / 12));
  }

  navigate(event: KeyboardEvent) {
    if (event.target instanceof HTMLSelectElement) return;
    if (event.metaKey || event.ctrlKey || event.altKey || event.shiftKey) return;
    const keys: Record<string, number> = {
      ArrowLeft: this.index() - 1,
      ArrowRight: this.index() + 1,
      Home: 0,
      End: this.last(),
    };
    if (!Object.hasOwn(keys, event.key)) return;
    event.preventDefault();
    this.select(keys[event.key]);
  }

  async copy(text: string, name: string) {
    this.playing.set(false);
    const id = ++this.copyId;
    try {
      await navigator.clipboard.writeText(text);
      if (id === this.copyId) this.feedback.set('Copied ' + name);
    } catch {
      if (id === this.copyId) this.feedback.set('Select the value to copy it manually.');
    }
  }
}

function fieldType(value: Value) {
  if (value === null) return 'null';
  if (typeof value === 'string') return 'text';
  if (typeof value === 'number') return 'number';
  return value.type === 'blob' ? 'blob · base64' : value.type;
}
