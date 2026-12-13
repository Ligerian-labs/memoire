import { Component, computed, input } from '@angular/core';
import { Kind } from '../api/memoire';

/** Castles are persistent, springs burstable. Keep each name's art stable across sorts and pages. */
@Component({
  selector: 'app-island',
  host: {
    'aria-hidden': 'true',
    '[style.background-position-x.%]': 'column()*50',
    '[style.background-position-y.%]': "kind()==='persistent'?0:100",
  },
  template: '',
  styles: `
    :host {
      display: block;
      width: var(--island-size, 64px);
      aspect-ratio: 1;
      flex: none;
      background-image: url('/islands.webp');
      background-size: 300% 200%;
      background-repeat: no-repeat;
    }
  `,
})
export class Island {
  readonly name = input.required<string>();
  readonly kind = input.required<Kind>();
  readonly column = computed(() => {
    let hash = 0;
    for (const letter of this.name()) hash = (hash * 31 + letter.charCodeAt(0)) >>> 0;
    return hash % 3;
  });
}
