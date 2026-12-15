import { Component, inject, output, signal } from '@angular/core';
import { Icon } from '../../../ui/icon';
import { Modal } from '../../../ui/modal';
import { GameSettings } from '../../../ui/game-controls';

type Step = 'start' | 'saved' | 'confirmed' | 'disputed';

@Component({
  selector: 'app-memory-guide',
  imports: [Icon, Modal],
  templateUrl: './guide.html',
  styleUrl: './guide.css',
  host: { '[class.still]': 'game.paused()' },
})
export class MemoryGuide {
  readonly game = inject(GameSettings);
  readonly closed = output<void>();
  readonly step = signal<Step>('start');
  readonly rings = Array.from({ length: 18 }, (_, i) => 10 * i);
  choose(next: Step) {
    this.step.set(next);
    this.game.chime(next === 'disputed' ? 329.63 : 493.88);
  }
}
