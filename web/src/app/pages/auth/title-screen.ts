import { Component, DestroyRef, ElementRef, inject, signal, viewChild } from '@angular/core';
import { Router, RouterOutlet } from '@angular/router';
import { Entry } from '../../ui/warp';
import { GameControls, GameSettings } from '../../ui/game-controls';
import { Icon } from '../../ui/icon';
import { Stack } from '../../ui/stack/stack';
import { Dust } from '../../ui/dust';

@Component({
  selector: 'app-title-screen',
  host: { '[class.launching]': 'launching()' },
  imports: [RouterOutlet, GameControls, Icon, Stack, Dust],
  template: `
    <canvas appDust></canvas>
    <header>
      <a class="brand" href="https://memoire.network"><img src="favicon.svg" alt="" />memoire</a>
      <app-game-controls />
      <a class="btn home" href="https://memoire.network"><app-icon name="back" />Back to site</a>
    </header>
    <main>
      <section>
        <div class="eyebrow">SQLite for AI agents</div>
        <router-outlet />
      </section>
      <app-stack #stack [open]="launching() || found().length === 3">
        @for (star of [1, 2, 3]; track star) {
          <div class="star" [class.right]="star === 2" [class.low]="star === 3">
            @if (!found().includes(star)) {
              <button
                type="button"
                (click)="collect(star)"
                [attr.aria-label]="'Collect star ' + star"
              >
                <svg viewBox="0 0 32 32" aria-hidden="true">
                  <path d="M16 0Q17 15 32 16Q17 17 16 32Q15 17 0 16Q15 15 16 0Z" />
                </svg>
              </button>
            } @else {
              <i aria-hidden="true"></i>
            }
          </div>
        }
        @if (found().length === 3) {
          <div class="shower" aria-hidden="true">
            @for (ray of rays; track ray) {
              <i [style.rotate.deg]="ray * 15" [style.animation-delay.ms]="(ray % 5) * 90"></i>
            }
          </div>
        }
      </app-stack>
    </main>
    <footer>
      <div class="score">
        <span role="status"
          ><app-icon name="orbit" />{{
            found().length === 3 ? 'Starfall!' : 'Collect stars · ' + found().length + ' / 3'
          }}</span
        >
        @if (found().length === 3) {
          <button type="button" class="btn small" (click)="found.set([])">Play again</button>
        }
      </div>
      @if (stack.live()) {
        <span class="hint"><app-icon name="orbit" />Drag to rotate</span>
      }
    </footer>
  `,
  styleUrl: './title-screen.css',
})
export class TitleScreen {
  private readonly router = inject(Router);
  private readonly destroy = inject(DestroyRef);
  private readonly game = inject(GameSettings);
  private readonly entry = inject(Entry);
  private readonly stack = viewChild.required('stack', { read: ElementRef<HTMLElement> });
  readonly launching = signal(false);
  readonly found = signal<number[]>([]);
  readonly rays = Array.from({ length: 24 }, (_, i) => i);

  async enter(url: string) {
    await this.launch('enter');
    if (!this.destroy.destroyed) await this.router.navigateByUrl(url);
  }

  async launch(kind: 'enter' | 'mail') {
    if (this.destroy.destroyed) return;
    this.launching.set(!this.game.paused());
    await this.entry.launch(kind, this.stack().nativeElement.getBoundingClientRect());
    this.launching.set(false);
  }

  collect(star: number): void {
    this.found.update((current) => [...current, star]);
    if (this.found().length === 3) this.game.chime(587, 740, 880, 1175, 1480, 1760);
    else this.game.chime(523, 659, 784);
  }
}
