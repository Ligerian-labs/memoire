import { Component, input } from '@angular/core';
import { Kind } from '../api/memoire';

/** A small, static counterpart to the interactive stack for lists and dialogs. */
@Component({
  selector: 'app-drive',
  host: { 'aria-hidden': 'true', '[class.burst]': "kind()==='burstable'" },
  template: '<img src="database.webp" loading="lazy" alt="" />',
  styles: `
    :host {
      display: grid;
      place-items: center;
      flex: none;
      width: var(--drive-size, 48px);
      aspect-ratio: 1;
    }
    img {
      width: 120%;
      margin-inline: -10%;
    }
    :host(.burst) {
      filter: hue-rotate(110deg);
    }
  `,
})
export class Drive {
  readonly kind = input.required<Kind>();
}
