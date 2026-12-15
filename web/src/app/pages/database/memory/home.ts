import {
  Component,
  ElementRef,
  viewChild,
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
import { Cafe } from './cafe';

@Component({
  selector: 'app-memory-home',
  imports: [Atlas, RouterLink, Cafe, Icon],
  providers: [DatabaseContext],
  template: `
    <section class="page">
      <header>
        <div>
          <h1>Team memory</h1>
          <p>Agents save notes here so they can find them again in later tasks.</p>
        </div>
        <button #helpButton class="btn" [class.dismiss]="guide()" (click)="toggleGuide()">
          @if (guide()) {
            Skip example <app-icon name="close" />
          } @else {
            <app-icon name="play" />How memory works
          }
        </button>
      </header>
      @if (guide()) {
        <app-cafe #lesson (finished)="toggleGuide()" />
      }
      @if (databases.error(); as error) {
        <p role="alert" class="alert">
          {{ describe(error) }}
          <button class="btn small" (click)="databases.reload()">Try again</button>
        </p>
      } @else if (databases.hasValue()) {
        @if (!selected()) {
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
        @if (selected()) {
          @if (ctx.error()) {
            <p class="alert" role="alert">
              {{ ctx.error() }} <button class="btn small" (click)="ctx.refresh()">Try again</button>
            </p>
          } @else if (ctx.database()?.name === selected()) {
            @if (ctx.database()?.state === 'active') {
              <app-atlas [standalone]="true" [compact]="guide()" />
            } @else {
              <p>This database expired. Choose another database.</p>
            }
          } @else {
            <p role="status">Opening memories…</p>
          }
        }
      } @else {
        <p role="status">Finding your team’s databases…</p>
      }
    </section>
  `,
  styles: `
    .page {
      padding: clamp(16px, 3vw, 44px) clamp(12px, 4vw, 70px);
      gap: 20px;
    }
    header {
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 8px;
      flex-wrap: wrap;
    }
    h1 {
      font-size: clamp(28px, 3vw, 48px);
    }
    header p {
      font-size: 15px;
      color: var(--ink-2);
      margin-top: 7px;
    }
    header .btn:not(.dismiss) {
      color: var(--accent);
      border-color: #baff3955;
      background: linear-gradient(110deg, #baff391a, transparent);
    }
    @media (max-width: 760px) {
      .page {
        gap: 12px;
      }
      header:has(.dismiss) p {
        display: none;
      }
      header .btn {
        padding: 0 10px;
        height: 34px;
        font-size: 12px;
        gap: 4px;
      }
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
  readonly guide = signal(showExample());
  private readonly lesson = viewChild<Cafe, ElementRef<HTMLElement>>('lesson', {
    read: ElementRef,
  });
  private readonly helpButton = viewChild.required<ElementRef<HTMLButtonElement>>('helpButton');
  toggleGuide() {
    this.guide.update((open) => !open);
    if (this.guide()) {
      requestAnimationFrame(() =>
        this.lesson()?.nativeElement.scrollIntoView({ block: 'nearest' }),
      );
    } else {
      try {
        sessionStorage.setItem('memoire.cafe.dismissed', 'yes');
      } catch {
        // With storage disabled the example can still be closed for this visit.
      }
      requestAnimationFrame(() => this.helpButton().nativeElement.focus());
    }
  }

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

function showExample() {
  try {
    return sessionStorage.getItem('memoire.cafe.dismissed') !== 'yes';
  } catch {
    return true;
  }
}
