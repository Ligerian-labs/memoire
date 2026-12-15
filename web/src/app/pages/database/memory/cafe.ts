import { Component, ElementRef, inject, output, signal, viewChild } from '@angular/core';
import { Icon } from '../../../ui/icon';
import { GameSettings } from '../../../ui/game-controls';
import { CafeCounter, Drink } from './counter';

type Stage = 'order' | 'note' | 'chat';
type Verdict = 'Unverified' | 'Confirmed' | 'Disputed';

// The example deliberately has no API or database context. Only the user's
// choice to put it away survives leaving the reader.
@Component({
  selector: 'app-cafe',
  imports: [CafeCounter, Icon],
  templateUrl: './cafe.html',
  styleUrl: './cafe.css',
  host: { role: 'region', 'aria-label': 'Café example', '[class.still]': 'game.paused()' },
})
export class Cafe {
  readonly game = inject(GameSettings);
  readonly finished = output<void>();
  readonly drinks: Drink[] = ['Latte', 'Mint tea', 'Cocoa'];
  readonly drink = signal<Drink>('Latte');
  readonly verdict = signal<Verdict>('Unverified');
  readonly stage = signal<Stage>('order');
  readonly useMemory = signal(true);
  private readonly content = viewChild.required<ElementRef<HTMLElement>>('content');
  pick(drink: Drink) {
    this.drink.set(drink);
    this.game.chime(392 + this.drinks.indexOf(drink) * 55);
  }
  advance(stage: Stage) {
    this.stage.set(stage);
    if (stage === 'order') {
      this.verdict.set('Unverified');
      this.useMemory.set(true);
    }
    this.game.chime(392, 523.25);
    requestAnimationFrame(() => this.content().nativeElement.focus({ preventScroll: true }));
  }
  review(verdict: Verdict) {
    this.verdict.update((previous) => (previous === verdict ? 'Unverified' : verdict));
    this.game.chime(verdict === 'Confirmed' ? 587 : 330);
  }
  compare(withMemory: boolean) {
    this.useMemory.set(withMemory);
    this.game.chime(withMemory ? 523 : 349);
  }
}
