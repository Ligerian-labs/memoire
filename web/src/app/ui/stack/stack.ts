import {
  Component,
  ElementRef,
  computed,
  effect,
  inject,
  input,
  signal,
  viewChild,
} from '@angular/core';
import { Kind } from '../../api/memoire';
import { GameSettings } from '../game-controls';
import { Entry } from '../warp';
import { makeRenderer } from './renderer';

@Component({
  selector: 'app-stack',
  host: { '[class.burst]': "kind()==='burstable'", '[class.expired]': 'expired()' },
  template: `
    <div class="orbit"><i></i></div>
    <div class="orbit second"><i></i></div>
    @if (!live()) {
      <img
        [src]="open() ? 'layers.webp' : 'database.webp'"
        [alt]="open() ? 'Open database layers' : 'Database stack'"
        draggable="false"
      />
    }
    <canvas
      #model
      [style.visibility]="live() ? null : 'hidden'"
      role="slider"
      aria-label="Rotate database"
      aria-valuemin="0"
      aria-valuemax="360"
      [attr.aria-valuenow]="degrees()"
      [attr.aria-valuetext]="degrees() + ' degrees'"
      tabindex="0"
      (pointerdown)="grab($event)"
      (pointermove)="move($event)"
      (lostpointercapture)="grip = null"
      (pointerleave)="lean = 0"
      (keydown)="turn($event)"
      (webglcontextlost)="$event.preventDefault(); lost.set(true)"
      (webglcontextrestored)="lost.set(false)"
    ></canvas>
    <ng-content />
  `,
  styleUrl: './stack.css',
})
export class Stack {
  private readonly game = inject(GameSettings);
  private readonly model = viewChild.required<ElementRef<HTMLCanvasElement>>('model');
  readonly kind = input<Kind>('persistent');
  readonly expired = input(false);
  readonly open = input(false);
  readonly live = signal(false);
  readonly lost = signal(false);
  readonly angle = signal(0);
  readonly degrees = computed(() => {
    const a = Math.round(this.angle());
    return a >= 0 && a <= 360 ? a : ((a % 360) + 360) % 360;
  });
  grip: { x: number; angle: number; id: number } | null = null;
  lean = 0;

  constructor() {
    // Starting the destination shader can stall the entire reveal on software GPUs.
    // Keep the poster until the flight ends and the first frame is ready.
    const entry = inject(Entry);
    const arriving = !!entry.flight();
    effect((cleanup) => {
      if (arriving && entry.flight()) return;
      const canvas = this.model().nativeElement;
      if (this.game.paused() || this.lost()) return;
      const renderer = makeRenderer(canvas);
      if (!renderer) return;
      let request = 0,
        last = 0,
        time = 0,
        yaw = 0,
        roll = 0,
        reveal = 0.56;
      let scale = Math.min(devicePixelRatio, 1.7),
        slow = 0;
      const frame = (now: number) => {
        request = requestAnimationFrame(frame);
        if (!last && arriving) reveal = this.open() ? 1 : 0;
        const elapsed = last ? now - last : 32;
        if (elapsed < (this.grip ? 14 : 32)) return;
        last = now;
        if (elapsed > 58 && ++slow > 12) {
          scale = Math.max(0.7, scale * 0.8);
          slow = 0;
        }
        const size = Math.max(1, Math.min(1250, Math.round(canvas.clientWidth * scale)));
        if (canvas.width !== size) canvas.width = canvas.height = size;
        const dt = Math.min(60, elapsed) / 1000;
        time += dt;
        const follow = 1 - Math.exp(-9 * dt);
        yaw += ((this.angle() * Math.PI) / 180 - yaw) * follow;
        roll += (this.lean - roll) * follow;
        reveal += ((this.open() ? 1 : 0) - reveal) * (1 - Math.exp(-5 * dt));
        if (reveal < 0.001) reveal = 0;
        renderer.draw(
          size,
          time,
          yaw + 0.055 * Math.sin(0.62 * time),
          0.473 - 0.22 * reveal + 0.018 * Math.sin(0.68 * time),
          (0.235 + roll + 0.018 * Math.sin(0.7 * time)) * (1 - reveal),
          0,
          reveal,
          2,
        );
        this.live.set(true);
      };
      const visibility = new IntersectionObserver(([entry]) => {
        cancelAnimationFrame(request);
        if (entry.isIntersecting) request = requestAnimationFrame(frame);
      });
      visibility.observe(canvas);
      cleanup(() => {
        visibility.disconnect();
        cancelAnimationFrame(request);
        renderer.dispose();
        this.live.set(false);
        this.grip = null;
      });
    });
  }
  grab(e: PointerEvent) {
    if (e.button !== 0 || this.grip) return;
    this.model().nativeElement.setPointerCapture(e.pointerId);
    this.grip = { x: e.clientX, angle: this.angle(), id: e.pointerId };
  }
  move(e: PointerEvent) {
    const box = this.model().nativeElement.getBoundingClientRect();
    this.lean = (0.5 - (e.clientX - box.left) / box.width) * 0.2;
    if (this.grip?.id === e.pointerId)
      this.angle.set(this.grip.angle + ((e.clientX - this.grip.x) * 400) / box.width);
  }
  turn(e: KeyboardEvent) {
    const current = this.degrees();
    const target: Record<string, number> = {
      ArrowRight: current + 15,
      ArrowLeft: current - 15,
      ArrowUp: current + 15,
      ArrowDown: current - 15,
      Home: 0,
      End: 360,
    };
    if (!Object.hasOwn(target, e.key)) return;
    e.preventDefault();
    this.angle.update((a) => a + Math.max(0, Math.min(360, target[e.key])) - current);
  }
}
