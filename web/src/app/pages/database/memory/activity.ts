import { Component, computed, inject, linkedSignal, output, resource, signal } from '@angular/core';
import { DatabaseContext } from '../context';
import { describe } from '../../../messages';
import { timestamp } from '../../../format';
import { Icon } from '../../../ui/icon';
import { MemoryEvent } from '../../../api/memory';

const eventLabels = new Map([
  ['remember', 'Saved a memory'],
  ['revise', 'Edited a memory'],
  ['confirm', 'Confirmed a memory'],
  ['dispute', 'Raised a concern'],
  ['resolve', 'Resolved a concern'],
  ['forget', 'Forgot a memory'],
  ['supersede', 'Replaced a memory'],
  ['link', 'Added a link'],
  ['unlink', 'Removed a link'],
]);

@Component({
  selector: 'app-activity',
  imports: [Icon],
  template: `
    <header>
      <h3>Recent activity</h3>
      <button class="btn small ghost" aria-label="Refresh events" (click)="log.reload()">
        <app-icon name="refresh" />
      </button>
    </header>
    @if (log.error(); as error) {
      <p role="alert">{{ describe(error) }}</p>
    } @else if (log.isLoading()) {
      <p>Loading events…</p>
    } @else if (log.hasValue()) {
      <p>
        {{ events().length }} of {{ log.value().matching }} event{{
          log.value().matching === 1 ? '' : 's'
        }}
        · latest 250
      </p>
      <div class="filters">
        <select aria-label="Event type" #verb (change)="type.set(verb.value)">
          <option value="">All events</option>
          @for (v of types(); track v) {
            <option [value]="v">{{ eventLabel(v) }}</option>
          }
        </select>
        <select aria-label="Event agent" #who (change)="agent.set(who.value)">
          <option value="">All agents</option>
          @for (v of agents(); track v) {
            <option [value]="v">{{ v }}</option>
          }
        </select>
      </div>
      @if (events()[index()]; as event) {
        <div class="ticks" aria-hidden="true">
          @for (e of events(); track e.seq) {
            <i [class]="e.verb" [class.chosen]="e.seq === event.seq"></i>
          }
        </div>
        <input
          type="range"
          min="0"
          [max]="events().length - 1"
          [value]="index()"
          #slider
          (input)="index.set(slider.valueAsNumber)"
          aria-label="Browse events"
          [attr.aria-valuetext]="event.verb + ' ' + timestamp(event.created_at)"
        />
        <div class="step">
          <button
            class="btn small"
            aria-label="Earlier event"
            [disabled]="!index()"
            (click)="index.set(index() - 1)"
          >
            <app-icon name="back" />
          </button>
          {{ index() + 1 }} / {{ events().length }}
          <button
            class="btn small"
            aria-label="Later event"
            [disabled]="index() === events().length - 1"
            (click)="index.set(index() + 1)"
          >
            <app-icon name="arrow" />
          </button>
        </div>
        <article aria-live="polite">
          <strong
            >{{ eventLabel(event.verb) }}
            @if (event.rev) {
              · v{{ event.rev }}
            }
          </strong>
          <b>{{ event.agent || 'Unspecified agent' }}</b>
          <time>{{ timestamp(event.created_at) }}</time>
          <p>{{ event.summary }}</p>
          <button class="btn small" (click)="picked.emit(event)">
            Read memory <app-icon name="arrow" />
          </button>
          <small
            >Opens the current memory and highlights the version from this event when
            available.</small
          >
        </article>
      } @else {
        <p>No events match.</p>
      }
    }
  `,
  styles: `
    :host {
      display: grid;
      grid-template-columns: minmax(0, 1fr);
      gap: 10px;
      padding: 12px 14px;
      color: var(--ink-3);
      font-size: 12px;
    }
    header,
    .step,
    .filters,
    .ticks {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 6px;
    }
    select {
      font-size: 12px;
      height: 32px;
      padding: 0 6px;
      max-width: 49%;
    }
    .ticks {
      height: 44px;
      align-items: end;
      gap: 1px;
    }
    i {
      flex: 1;
      background: var(--rule-strong);
      height: 40%;
    }
    .remember {
      height: 55%;
      background: #82ceff;
    }
    .confirm {
      height: 70%;
      background: var(--ok);
    }
    .dispute {
      height: 95%;
      background: var(--danger);
    }
    .revise {
      height: 80%;
      background: #c3a2ff;
    }
    .chosen {
      background: var(--accent);
      box-shadow: 0 0 7px var(--accent);
    }
    input {
      accent-color: var(--accent);
      width: 100%;
      margin: 0;
    }
    article {
      display: grid;
      gap: 8px;
      overflow-wrap: anywhere;
      border-top: 1px solid var(--rule);
      padding: 12px 0;
    }
    strong {
      color: var(--accent);
      font: 13px var(--mono);
    }
    article p,
    b,
    h3 {
      font-size: 14px;
      color: var(--ink);
    }
    small {
      font-size: 12px;
    }
  `,
})
export class Activity {
  private readonly ctx = inject(DatabaseContext);
  readonly picked = output<MemoryEvent>();
  readonly eventLabel = (verb: string) => eventLabels.get(verb) ?? verb.replaceAll('_', ' ');
  readonly log = resource({
    params: () => this.ctx.name(),
    loader: ({ params, abortSignal }) => this.ctx.memoire.events(params, abortSignal),
  });
  readonly describe = describe;
  readonly timestamp = timestamp;
  readonly all = computed(() =>
    this.log.hasValue() ? [...this.log.value().events].reverse() : [],
  );
  readonly type = linkedSignal(() => {
    this.all();
    return '';
  });
  readonly agent = linkedSignal(() => {
    this.all();
    return '';
  });
  readonly types = computed(() => [...new Set(this.all().map((e) => e.verb))]);
  readonly agents = computed(() => [
    ...new Set(
      this.all()
        .map((e) => e.agent)
        .filter(Boolean),
    ),
  ]);
  readonly events = computed(() =>
    this.all().filter(
      (e) =>
        (!this.type() || this.type() === e.verb) && (!this.agent() || this.agent() === e.agent),
    ),
  );
  readonly index = linkedSignal(() => this.events().length - 1);
}
