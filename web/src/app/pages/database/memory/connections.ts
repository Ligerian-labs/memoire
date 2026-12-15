import { Component, computed, inject, input, output } from '@angular/core';
import { Graph } from '../../../api/memory';
import { GameSettings } from '../../../ui/game-controls';
import { Icon } from '../../../ui/icon';
import { neighbors } from './constellation';
import { relationLabel } from './language';

@Component({
  selector: 'app-connections',
  imports: [Icon],
  templateUrl: './connections.html',
  styleUrl: './connections.css',
  host: { '[class.still]': 'game.paused()' },
})
export class Connections {
  readonly game = inject(GameSettings);
  readonly graph = input.required<Graph>();
  readonly picked = output<string>();
  readonly explore = output<void>();
  readonly relationLabel = relationLabel;
  readonly links = computed(() => neighbors(this.graph()));
  readonly related = computed(() => this.links().filter((l) => l.node.sort === 'memory'));
  readonly rings = Array.from({ length: 28 }, (_, i) => i);
  readonly stars = Array.from({ length: 105 }, (_, i) => ({
    x: (i * 137.51) % 320,
    y: (i * i * 37.79) % 180,
  }));
  readonly satellites = computed(() => {
    const visible = this.links().slice(0, 8);
    return visible.map((link, i) => {
      const angle = (i * Math.PI * 2) / visible.length + 0.44;
      return { color: link.color, x: 160 + 123 * Math.cos(angle), y: 90 + 72 * Math.sin(angle) };
    });
  });
}
