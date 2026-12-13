import { Component, DestroyRef, Injectable, inject, signal } from '@angular/core';
import { Icon } from './icon';

/** Session-only preferences. No audio resources until the player explicitly opts in. */
@Injectable({ providedIn: 'root' })
export class GameSettings {
  private readonly reduced = matchMedia('(prefers-reduced-motion: reduce)');
  readonly paused = signal(this.reduced.matches);
  readonly sound = signal(false);
  readonly tableView = signal(false);
  readonly unavailable = signal(typeof AudioContext === 'undefined');
  private audio?: AudioContext;

  constructor() {
    const update = () => this.paused.set(this.reduced.matches);
    this.reduced.addEventListener('change', update);
    inject(DestroyRef).onDestroy(() => {
      this.reduced.removeEventListener('change', update);
      void this.audio?.close();
    });
  }

  async toggleSound(): Promise<void> {
    if (this.sound()) {
      this.sound.set(false);
      void this.audio?.close();
      this.audio = undefined;
      return;
    }
    try {
      this.audio ??= new AudioContext();
      await this.audio.resume();
      this.sound.set(true);
      this.chime(392, 494, 587);
    } catch {
      this.unavailable.set(true);
    }
  }

  chime(...notes: number[]): void {
    const audio = this.audio;
    if (!audio || !this.sound()) return;
    notes.forEach((hz, i) => {
      const start = audio.currentTime + 0.095 * i;
      const voice = audio.createOscillator();
      const gain = audio.createGain();
      voice.type = 'triangle';
      voice.frequency.value = hz;
      gain.gain.setValueAtTime(0, start);
      gain.gain.linearRampToValueAtTime(0.085, start + 0.012);
      gain.gain.exponentialRampToValueAtTime(0.0001, start + 0.6);
      voice.connect(gain).connect(audio.destination);
      voice.start(start);
      voice.stop(start + 0.61);
    });
  }
}

@Component({
  selector: 'app-game-controls',
  imports: [Icon],
  host: { '(document:fullscreenchange)': 'fullscreen.set(isFullscreen())' },
  template: `
    @if (!game.unavailable()) {
      <button
        class="btn"
        type="button"
        aria-label="Sound"
        [attr.aria-pressed]="game.sound()"
        [title]="game.sound() ? 'Mute sound' : 'Enable sound'"
        (click)="game.toggleSound()"
      >
        <app-icon [name]="game.sound() ? 'sound' : 'mute'" />
      </button>
    }
    <button
      class="btn"
      type="button"
      [title]="game.paused() ? 'Resume animations' : 'Pause animations'"
      (click)="game.paused.set(!game.paused())"
    >
      <app-icon [name]="game.paused() ? 'play' : 'pause'" />
    </button>
    @if (canExpand()) {
      <button
        class="btn"
        type="button"
        [title]="fullscreen() ? 'Exit fullscreen' : 'Enter fullscreen'"
        (click)="expand()"
      >
        <app-icon [name]="fullscreen() ? 'shrink' : 'expand'" />
      </button>
    }
  `,
  styles: `
    :host {
      display: flex;
      gap: 10px;
    }
    .btn {
      width: 40px;
      height: 40px;
      justify-content: center;
      padding: 0;
      font-size: 19px;
      background: #100c32db;
      border: 2px solid #9182c4;
      box-shadow:
        0 3px #090623,
        inset 0 -3px #392a61;
    }
    .btn:hover {
      color: var(--gold);
      border-color: currentColor;
    }
    button[aria-pressed='true'] {
      color: var(--gold);
    }
    @media (max-width: 600px) {
      :host {
        gap: 7px;
      }
      .btn {
        width: 36px;
        height: 36px;
        font-size: 16px;
      }
    }
  `,
})
export class GameControls {
  readonly game = inject(GameSettings);
  readonly canExpand = signal(document.fullscreenEnabled);
  readonly fullscreen = signal(this.isFullscreen());

  isFullscreen(): boolean {
    return !!document.fullscreenElement;
  }

  async expand(): Promise<void> {
    try {
      if (this.isFullscreen()) await document.exitFullscreen();
      else await document.documentElement.requestFullscreen();
    } catch {
      this.canExpand.set(false);
    }
  }
}
