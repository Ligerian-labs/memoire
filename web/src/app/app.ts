import { Component, inject } from '@angular/core';
import { RouterOutlet } from '@angular/router';
import { Entry, Warp } from './ui/warp';
import { GameSettings } from './ui/game-controls';

@Component({
  selector: 'app-root',
  imports: [RouterOutlet, Warp],
  host: { '[class.still]': 'game.paused()', '(click)': 'feedback($event)' },
  template: `
    <router-outlet />
    @if (entry.flight(); as flight) {
      <app-warp [flight]="flight" />
    }
  `,
})
export class App {
  readonly entry = inject(Entry);
  readonly game = inject(GameSettings);

  feedback(event: MouseEvent): void {
    if (
      event.target instanceof Element &&
      event.target.closest('a, .btn.primary:not(.playback), .btn.write, .segmented button')
    ) {
      this.game.chime(392, 523);
    }
  }
}
