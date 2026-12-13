import { Component, inject } from '@angular/core';
import { RouterOutlet } from '@angular/router';
import { GameSettings } from './ui/game-controls';

@Component({
  selector: 'app-root',
  imports: [RouterOutlet],
  host: { '[class.still]': 'game.paused()', '(click)': 'feedback($event)' },
  template: '<router-outlet />',
})
export class App {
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
