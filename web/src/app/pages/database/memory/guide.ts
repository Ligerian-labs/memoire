import { Component, output } from '@angular/core';
import { Icon } from '../../../ui/icon';
import { Modal } from '../../../ui/modal';
import { Cafe } from './cafe';

@Component({
  selector: 'app-memory-guide',
  imports: [Cafe, Icon, Modal],
  template: `
    <dialog appModal aria-labelledby="guide-title" (closed)="closed.emit()">
      <header>
        <h2 id="guide-title">How memory works</h2>
        <button class="btn small ghost" aria-label="Close example" (click)="closed.emit()">
          <app-icon name="close" />
        </button>
      </header>
      <app-cafe (finished)="closed.emit()" />
    </dialog>
  `,
  styles: `
    dialog.modal {
      width: min(1060px, calc(100vw - 24px));
    }
    dialog.modal header {
      padding: 14px 18px;
      align-items: center;
    }
    h2 {
      font-size: 19px;
    }
    app-cafe {
      border: none;
      border-radius: 0;
    }
  `,
})
export class MemoryGuide {
  readonly closed = output<void>();
}
