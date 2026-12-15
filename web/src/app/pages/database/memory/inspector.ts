import { Component, computed, input, linkedSignal, output, signal } from '@angular/core';
import { RecordHistory } from '../../../api/memory';
import { timestamp } from '../../../format';
import { Icon } from '../../../ui/icon';
import { scopeLabel, statusLabel } from './language';
import { MemoryReplay } from './replay';

@Component({
  selector: 'app-inspector',
  imports: [Icon, MemoryReplay],
  templateUrl: './inspector.html',
  styleUrl: './inspector.css',
})
export class Inspector {
  readonly record = input.required<RecordHistory>();
  readonly replaying = signal(false);
  closeReplay(trigger: HTMLButtonElement) {
    this.replaying.set(false);
    requestAnimationFrame(() => trigger.focus());
  }
  readonly revision = input<number | null>(null);
  readonly tagged = output<string>();
  readonly picked = output<string>();
  readonly timestamp = timestamp;
  readonly scopeLabel = scopeLabel;
  readonly statusLabel = statusLabel;
  readonly current = computed(() => this.record().confirmations.filter((c) => c.counts));
  readonly concerns = computed(() => this.record().disputes.filter((d) => !d.resolved_at));
  readonly index = linkedSignal(() => {
    const revisions = this.record().revisions;
    const found = revisions.findIndex((r) => r.rev === this.revision());
    return found === -1 ? revisions.length - 1 : found;
  });
  readonly version = computed(() => this.record().revisions[this.index()]);
  readonly previous = computed(() => this.record().revisions[this.index() - 1]);
}
