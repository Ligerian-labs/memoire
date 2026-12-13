import { Component, computed, input, linkedSignal, output } from '@angular/core';
import { RecordHistory } from '../../../api/memory';
import { timestamp } from '../../../format';

@Component({
  selector: 'app-inspector',
  templateUrl: './inspector.html',
  styleUrl: './inspector.css',
})
export class Inspector {
  readonly record = input.required<RecordHistory>();
  readonly revision = input<number | null>(null);
  readonly tagged = output<string>();
  readonly picked = output<string>();
  readonly timestamp = timestamp;
  readonly index = linkedSignal(() => {
    const revisions = this.record().revisions;
    const found = revisions.findIndex((r) => r.rev === this.revision());
    return found === -1 ? revisions.length - 1 : found;
  });
  readonly version = computed(() => this.record().revisions[this.index()]);
  readonly previous = computed(() => this.record().revisions[this.index() - 1]);
}
