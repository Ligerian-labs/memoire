import { Component, inject, input } from '@angular/core';
import { GameSettings } from '../../../ui/game-controls';

export type Drink = 'Latte' | 'Mint tea' | 'Cocoa';

@Component({
  selector: 'app-cafe-counter',
  templateUrl: './counter.html',
  styleUrl: './counter.css',
  host: {
    'aria-hidden': 'true',
    '[class.still]': 'game.paused()',
    '[class.day]': 'tomorrow()',
    '[class.waiting]': '!shown() || disputed()',
  },
})
export class CafeCounter {
  readonly game = inject(GameSettings);
  readonly drink = input.required<Drink>();
  readonly saved = input.required<boolean>();
  readonly tomorrow = input.required<boolean>();
  readonly shown = input.required<boolean>();
  readonly disputed = input.required<boolean>();
  readonly stars = Array.from({ length: 58 }, (_, i) => ({
    x: (i * 193) % 596,
    y: (i * i * 27 + i * 49) % 181,
    size: 0.45 + (i % 5) * 0.19,
  }));
}
