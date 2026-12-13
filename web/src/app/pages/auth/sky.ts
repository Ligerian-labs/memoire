import { Component, input, output } from '@angular/core';

// The scenery, particles and hit targets all share the artwork's coordinate system.
@Component({
  selector: 'app-sky',
  styleUrl: './sky.css',
  template: `
    <div class="scene" [class.won]="found().length === 3">
      <div class="lights" aria-hidden="true">
        @for (point of lights; track $index) {
          <i
            [style.left.%]="point[0]"
            [style.top.%]="point[1]"
            [style.animation-delay.s]="-$index * 0.73"
          ></i>
        }
        <div class="waterfall"></div>
        <div class="waterfall far"></div>
        <div class="waterfall near"></div>
        @for (n of sparks; track n) {
          <b
            [style.left.%]="52 + ((n * 7) % 48)"
            [style.top.%]="75 + ((n * 13) % 25)"
            [style.animation-delay.s]="-n * 0.31"
          ></b>
        }
        <span class="meteor"></span>
        @if (found().length === 3) {
          @for (n of sparks; track n) {
            <span
              class="meteor shower"
              [style.left.%]="36 + ((n * 17) % 76)"
              [style.animation-delay.s]="n * 0.13"
            ></span>
          }
        }
      </div>
      @for (point of stars; track $index; let i = $index) {
        <div class="star" [style.left.%]="point[0]" [style.top.%]="point[1]">
          @if (!found().includes(i)) {
            <button
              type="button"
              (click)="picked.emit(i)"
              [attr.aria-label]="'Collect star ' + (i + 1)"
            >
              <img src="favicon.svg" alt="" [style.animation-delay.s]="-i * 0.48" />
            </button>
          } @else {
            <span class="burst" aria-hidden="true">+1</span>
          }
        </div>
      }
    </div>
  `,
})
export class Sky {
  readonly found = input.required<number[]>();
  readonly picked = output<number>();
  readonly stars = [
    [54, 36],
    [92, 31],
    [67, 76],
  ];
  readonly lights = [
    [8.3, 12],
    [25.2, 9.3],
    [39.3, 18.3],
    [50.4, 18.2],
    [55, 4.3],
    [57.1, 12.2],
    [70.8, 4.6],
    [80.9, 4.4],
    [84.6, 16.3],
    [94.6, 27.7],
    [64, 45],
    [74, 44],
  ];
  readonly sparks = Array.from({ length: 22 }, (_, i) => i);
}
