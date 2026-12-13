import {
  AfterViewInit,
  Component,
  ElementRef,
  Injectable,
  OnDestroy,
  inject,
  input,
  signal,
  viewChild,
} from '@angular/core';
import { GameSettings } from './game-controls';
import { drawWarp, Flight } from './warp-field';

@Injectable({ providedIn: 'root' })
export class Entry {
  private readonly game = inject(GameSettings);
  readonly flight = signal<Flight | null>(null);

  async launch(kind: Flight['kind'], stack: DOMRect): Promise<void> {
    if (kind === 'mail') this.game.chime(659, 988, 1319, 1568);
    else this.game.chime(330, 494, 659, 784, 988, 1319);
    if (this.game.paused() || document.hidden) return;
    const flight = {
      kind,
      x: (stack.left + stack.width / 2) / innerWidth,
      y: (stack.top + stack.height / 2) / innerHeight,
      start: performance.now(),
    };
    this.flight.set(flight);
    // Keep the overlay lifetime independent of both rendering and route loading.
    setTimeout(() => {
      if (this.flight() === flight) this.flight.set(null);
    }, 1100);
    // Switch screens under cover. Never wait for a canvas frame or animationend
    // to navigate (background tabs can suspend both).
    await new Promise<void>((resolve) => setTimeout(resolve, 260));
  }
}

/** Lives outside the router outlet so the same flight spans both screens. */
@Component({
  selector: 'app-warp',
  host: {
    'aria-hidden': 'true',
    '[class]': 'flight().kind',
    '(click)': 'finish()',
    '(document:keydown.escape)': 'finish()',
  },
  template: '<canvas #sky></canvas>',
  styles: `
    :host {
      position: fixed;
      inset: 0;
      z-index: 20;
      cursor: pointer;
    }
    canvas {
      display: block;
      width: 100%;
      height: 100%;
    }
  `,
})
export class Warp implements AfterViewInit, OnDestroy {
  readonly flight = input.required<Flight>();
  private readonly sky = viewChild.required<ElementRef<HTMLCanvasElement>>('sky');
  private readonly entry = inject(Entry);
  private readonly game = inject(GameSettings);
  private frame = 0;

  finish() {
    this.entry.flight.set(null);
  }

  ngAfterViewInit() {
    const canvas = this.sky().nativeElement;
    const ctx = canvas.getContext('2d');
    const animate = (now: number) => {
      const flight = this.flight();
      const elapsed = Math.max(0, now - flight.start);
      if (!ctx || this.game.paused()) {
        this.finish();
        return;
      }
      const width = canvas.clientWidth;
      const height = canvas.clientHeight;
      const scale = Math.min(devicePixelRatio, 1.5, 1920 / Math.max(width, height));
      if (
        canvas.width !== Math.round(width * scale) ||
        canvas.height !== Math.round(height * scale)
      ) {
        canvas.width = Math.round(width * scale);
        canvas.height = Math.round(height * scale);
      }
      ctx.setTransform(scale, 0, 0, scale, 0, 0);
      ctx.clearRect(0, 0, width, height);
      drawWarp(ctx, width, height, flight, elapsed);
      this.frame = requestAnimationFrame(animate);
    };
    this.frame = requestAnimationFrame(animate);
  }

  ngOnDestroy() {
    cancelAnimationFrame(this.frame);
  }
}
