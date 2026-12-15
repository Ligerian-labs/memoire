import {
  Component,
  effect,
  inject,
  linkedSignal,
  resource,
  signal,
  untracked,
} from '@angular/core';
import { RouterLink } from '@angular/router';
import { Api } from '../../../api/api';
import { describe } from '../../../messages';
import { Icon } from '../../../ui/icon';
import { SessionStore } from '../../../session';
import { DatabaseContext } from '../context';
import { Atlas } from './atlas';
import { MemoryGuide } from './guide';

@Component({
  selector: 'app-memory-home',
  imports: [Atlas, RouterLink, MemoryGuide, Icon],
  providers: [DatabaseContext],
  template: `
    <section class="page">
      @if (databases.error(); as error) {
        <p role="alert" class="alert">
          {{ describe(error) }}
          <button class="btn small" (click)="databases.reload()">Try again</button>
        </p>
      } @else if (databases.hasValue()) {
        @if (!selected()) {
          <h1>Team memory</h1>
          <p>
            Agents can save notes for later tasks. Try a short example to see how another agent
            finds and checks a note.
          </p>
          @if (databases.value().length) {
            <p>Each database keeps its own notes. Choose the one your agents use.</p>
          } @else {
            <p>Once your team has a database, your agents can share notes here.</p>
            <a routerLink="/databases">Go to databases</a>
          }
        }
        @if (databases.value().length > 1) {
          <label class="picker"
            >Memory database
            <select aria-label="Memory database" #picker (change)="selected.set(picker.value)">
              <option value="" disabled [selected]="!selected()">Choose a database</option>
              @for (name of databases.value(); track name) {
                <option [value]="name" [selected]="name === selected()">{{ name }}</option>
              }
            </select>
          </label>
        }
        @if (!selected()) {
          <button class="btn" (click)="guide.set(true)">
            <app-icon name="play" />How memory works
          </button>
          @if (guide()) {
            <app-memory-guide (closed)="guide.set(false)" />
          }
        } @else if (ctx.error()) {
          <p class="alert" role="alert">
            {{ ctx.error() }} <button class="btn small" (click)="ctx.refresh()">Try again</button>
          </p>
        } @else if (ctx.database()?.name === selected()) {
          @if (ctx.database()?.state === 'active') {
            <app-atlas [standalone]="true" />
          } @else {
            <p>This database expired. Choose another database.</p>
          }
        } @else {
          <p role="status">Opening memories…</p>
        }
      } @else {
        <p role="status">Finding your team’s databases…</p>
      }
    </section>
  `,
  styles: `
    .page {
      padding: clamp(16px, 3vw, 44px) clamp(12px, 4vw, 70px);
      gap: 14px;
    }
    .page > p {
      max-width: 62ch;
      color: var(--ink-2);
      font-size: 16px;
      line-height: 1.5;
    }
    .picker {
      display: flex;
      align-items: center;
      gap: 12px;
      flex-wrap: wrap;
      font-size: 13px;
      color: var(--ink-3);
    }
    select {
      font-size: 13px;
      height: 34px;
      max-width: 100%;
    }
    .btn {
      justify-self: start;
    }
  `,
})
export class MemoryHome {
  private readonly api = inject(Api);
  private readonly session = inject(SessionStore);
  readonly ctx = inject(DatabaseContext);
  readonly describe = describe;
  readonly guide = signal(false);
  readonly databases = resource({
    params: () => this.session.teamId() ?? undefined,
    loader: async ({ params, abortSignal }) => {
      const api = this.api.memoire.forTeam(params);
      const names: string[] = [];
      let cursor: string | null = null;
      do {
        abortSignal.throwIfAborted();
        const page = await api.list('active', cursor);
        names.push(...page.items.map((db) => db.name));
        cursor = page.next_cursor;
      } while (cursor);
      return names;
    },
  });
  readonly selected = linkedSignal(() => {
    const names = this.databases.hasValue() ? this.databases.value() : [];
    return names.includes('memory') ? 'memory' : names.length === 1 ? names[0] : '';
  });
  constructor() {
    effect(() => {
      const name = this.selected();
      if (name) untracked(() => void this.ctx.open(name));
    });
  }
}
