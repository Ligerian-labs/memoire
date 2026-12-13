import { Component, inject, signal } from '@angular/core';
import { GameControls, GameSettings } from '../../ui/game-controls';
import { Icon } from '../../ui/icon';
import { Sky } from './sky';

@Component({
  selector: 'app-title-screen',
  imports: [GameControls, Icon, Sky],
  template: `
    <a class="home" href="https://memoire.network"><app-icon name="back" />memoire.network</a>
    <app-game-controls />
    <main>
      <img class="logo" src="wordmark.svg" alt="memoire" width="414" height="108" />
      <div class="frame"><ng-content /></div>
    </main>
    <app-sky [found]="found()" (picked)="collect($event)" />
    <div class="score">
      <span role="status"
        ><img src="favicon.svg" width="24" height="24" alt="Stars" />
        {{ found().length === 3 ? 'Starfall!' : found().length + ' / 3' }}
      </span>
      @if (found().length === 3) {
        <button type="button" class="btn" (click)="found.set([])">Play again</button>
      }
    </div>
  `,
  styleUrl: './title-screen.css',
})
export class TitleScreen {
  private readonly game = inject(GameSettings);
  readonly found = signal<number[]>([]);

  collect(star: number): void {
    this.found.update((current) => [...current, star]);
    if (this.found().length === 3) this.game.chime(587, 740, 880, 1175, 1480, 1760);
    else this.game.chime(523, 659, 784);
  }
}
