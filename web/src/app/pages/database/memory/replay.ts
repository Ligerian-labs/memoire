import {
  Component,
  computed,
  ElementRef,
  inject,
  input,
  output,
  signal,
  viewChild,
} from '@angular/core';
import { RecordHistory } from '../../../api/memory';
import { DatePipe } from '@angular/common';
import { GameSettings } from '../../../ui/game-controls';
import { Icon } from '../../../ui/icon';
import { Modal } from '../../../ui/modal';
import { scopeLabel, statusLabel } from './language';
import { MemoryTrial } from './trial';

type Revision = RecordHistory['revisions'][number];
type Step =
  | { label: 'Saved' | 'Edited' | 'Replaced' | 'Forgotten'; version: Revision; before?: Revision }
  | { label: 'Confirmed'; check: RecordHistory['confirmations'][number] }
  | { label: 'Disputed' | 'Resolved'; concern: RecordHistory['disputes'][number] }
  | { label: 'Now' };

const icons = {
  Saved: 'save',
  Edited: 'file',
  Replaced: 'refresh',
  Forgotten: 'closed',
  Confirmed: 'check',
  Disputed: 'flag',
  Resolved: 'check',
  Now: 'search',
} as const;

// A review is tied to a version. Resolution can happen much later, after other edits.
export function story({
  revisions,
  confirmations,
  disputes,
}: Pick<RecordHistory, 'revisions' | 'confirmations' | 'disputes'>) {
  const events: (Step & { at: string; rev: number })[] = [];
  for (const [i, version] of revisions.entries()) {
    const label =
      version.status === 'superseded'
        ? 'Replaced'
        : version.status === 'forgotten'
          ? 'Forgotten'
          : version.rev === 1
            ? 'Saved'
            : 'Edited';
    events.push({
      label,
      at: version.created_at,
      rev: version.rev,
      version,
      before: revisions[i - 1],
    });
  }
  for (const check of confirmations) {
    events.push({ label: 'Confirmed', at: check.created_at, rev: check.rev, check });
  }
  for (const concern of disputes) {
    events.push({ label: 'Disputed', at: concern.created_at, rev: concern.rev, concern });
    if (concern.resolved_at) {
      events.push({ label: 'Resolved', at: concern.resolved_at, rev: Infinity, concern });
    }
  }
  events.sort((a, b) => Date.parse(a.at) - Date.parse(b.at) || a.rev - b.rev);
  events.push({ label: 'Now', at: '', rev: 0 });
  return events;
}

// Emphasize the changed passage while keeping the surrounding text readable.
export function editParts(before: string, after: string) {
  const a = before.match(/\s+|\S+/gu) ?? [];
  const b = after.match(/\s+|\S+/gu) ?? [];
  const n = Math.min(a.length, b.length);
  let left = 0;
  let right = 0;
  while (left < n && a[left] === b[left]) left++;
  while (right < n - left && a.at(-right - 1) === b.at(-right - 1)) right++;
  return {
    start: a.slice(0, left).join(''),
    old: a.slice(left, a.length - right).join(''),
    current: b.slice(left, b.length - right).join(''),
    end: a.slice(a.length - right).join(''),
  };
}

function changes(before: Revision, after: Revision) {
  const fields = (v: Revision) => ({
    Title: v.title,
    Note: v.body,
    Category: v.kind,
    Project: scopeLabel(v.scope),
    Tags: v.tags.join(' · '),
    Sources: v.evidence.join('\n'),
  });
  const a = fields(before);
  const b = fields(after);
  return (Object.keys(a) as (keyof typeof a)[])
    .filter((key) => a[key] !== b[key])
    .map((key) => ({ field: key, ...editParts(a[key] || 'None', b[key] || 'None') }));
}

@Component({
  selector: 'app-memory-replay',
  imports: [DatePipe, Icon, Modal, MemoryTrial],
  templateUrl: './replay.html',
  styleUrl: './replay.css',
  host: { '[class.still]': 'game.paused()' },
})
export class MemoryReplay {
  readonly game = inject(GameSettings);
  readonly record = input.required<RecordHistory>();
  readonly closed = output<void>();
  readonly steps = computed(() => story(this.record()));
  readonly index = signal(0);
  readonly current = computed(() => this.steps()[this.index()]);
  readonly last = computed(() => this.steps().length - 1);
  readonly icons = icons;
  readonly statusLabel = statusLabel;
  readonly changes = computed(() => {
    const step = this.current();
    return step.label === 'Edited' && step.before ? changes(step.before, step.version) : [];
  });
  private readonly content = viewChild.required<ElementRef<HTMLElement>>('content');
  go(index: number) {
    if (index < 0 || index > this.last() || index === this.index()) return;
    this.index.set(index);
    this.content().nativeElement.scrollTop = 0;
    this.game.chime(this.current().label === 'Disputed' ? 329.63 : 493.88);
  }
}
