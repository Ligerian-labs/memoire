import { Component, computed, inject, input, output } from '@angular/core';
import { Memory } from '../../../api/memory';
import { Icon } from '../../../ui/icon';
import { GameSettings } from '../../../ui/game-controls';

const groups = [
  {
    status: 'confirmed',
    title: 'Confirmed',
    hint: 'A second check agrees',
    icon: 'check',
    color: '#91e8c1',
  },
  {
    status: 'inferred',
    title: 'Unverified',
    hint: 'Needs a second check',
    icon: 'history',
    color: '#c9aeff',
  },
  {
    status: 'disputed',
    title: 'Disputed',
    hint: 'Someone raised a concern',
    icon: 'flag',
    color: '#ff9393',
  },
] as const;

@Component({
  selector: 'app-memory-overview',
  imports: [Icon],
  templateUrl: './overview.html',
  styleUrl: './overview.css',
  host: { '[class.still]': 'game.paused()', '[class.compact]': 'compact()' },
})
export class MemoryOverview {
  readonly game = inject(GameSettings);
  readonly notes = input.required<Memory[]>();
  readonly selected = input.required<string>();
  readonly filterBy = output<string>();
  readonly compact = input(false);
  readonly summary = computed(() => {
    const notes = this.notes();
    const agents = new Set(notes.map((n) => n.author.agent).filter(Boolean));
    const count =
      notes.length === 100
        ? 'Latest 100 memories'
        : notes.length === 1
          ? '1 memory'
          : notes.length + ' memories';
    return notes.every((n) => n.author.agent)
      ? count + ' from ' + agents.size + (agents.size === 1 ? ' agent' : ' agents')
      : count;
  });
  readonly lanes = computed(() =>
    groups.map((group, i) => {
      const count = this.notes().filter((m) => m.status === group.status).length;
      // A narrow bundle of curves carries one bright bead per note.
      const curve = (x: number, offset: number) =>
        51 + Math.sin(x * 0.021 + i * 2.095) * (24 + offset) + offset * 0.42;
      const lines = Array.from({ length: 13 }, (_, j) =>
        Array.from({ length: 61 }, (_, k) => {
          const x = k * 6;
          return (k ? 'L' : 'M') + x + ' ' + curve(x, j * 1.35 - 8).toFixed(1);
        }).join(' '),
      );
      const beads = Array.from({ length: count }, (_, j) => {
        const x = 16 + ((j + 0.5) * 328) / count;
        return { x, y: curve(x, ((j * 7) % 13) - 6) };
      });
      return { ...group, count, lines, beads };
    }),
  );
}
