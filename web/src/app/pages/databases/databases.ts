import {
  Component,
  ElementRef,
  OnDestroy,
  effect,
  inject,
  signal,
  untracked,
  viewChildren,
} from '@angular/core';
import { FormsModule } from '@angular/forms';
import { Router, RouterLink } from '@angular/router';
import { Api } from '../../api/api';
import { Database } from '../../api/memoire';
import { bytes, duration, relative, timestamp } from '../../format';
import { describe } from '../../messages';
import { SessionStore } from '../../session';
import { GameSettings } from '../../ui/game-controls';
import { Icon } from '../../ui/icon';
import { Island } from '../../ui/island';
import { CreateDatabaseDialog } from './create-dialog';

@Component({
  selector: 'app-databases',
  imports: [FormsModule, RouterLink, CreateDatabaseDialog, Island, Icon],
  styleUrl: './databases.css',
  templateUrl: './databases.html',
})
export class Databases implements OnDestroy {
  private readonly api = inject(Api);
  private readonly router = inject(Router);
  readonly session = inject(SessionStore);
  private readonly game = inject(GameSettings);
  private readonly islands = viewChildren<ElementRef<HTMLAnchorElement>>('island');
  readonly tableView = this.game.tableView;
  readonly items = signal<Database[]>([]);
  readonly next = signal<string | null>(null);
  readonly loading = signal(true);
  readonly error = signal('');
  readonly creating = signal(false);
  readonly now = signal(Date.now());
  showExpired = false;
  /** Only the latest request may fill the table: a team switch or filter change supersedes the rest. */
  private generation = 0;
  private readonly tick = setInterval(() => this.now.set(Date.now()), 15_000);
  readonly bytes = bytes;
  readonly relative = relative;
  readonly timestamp = timestamp;
  readonly duration = duration;

  constructor() {
    effect(() => {
      this.session.teamId();
      untracked(() => {
        this.creating.set(false);
        void this.load();
      });
    });
  }

  ngOnDestroy(): void {
    clearInterval(this.tick);
  }

  async load(more = false): Promise<void> {
    const generation = ++this.generation;
    if (!more) {
      this.items.set([]);
      this.next.set(null);
    }
    this.loading.set(true);
    this.error.set('');
    try {
      const page = await this.api.memoire
        .forTeam(this.session.teamId())
        .list(this.showExpired ? 'all' : 'active', more ? this.next() : null);
      if (generation !== this.generation) return;
      this.items.update((items) => (more ? [...items, ...page.items] : page.items));
      this.next.set(page.next_cursor);
      this.now.set(Date.now());
    } catch (error) {
      if (generation === this.generation) this.error.set(describe(error));
    } finally {
      if (generation === this.generation) this.loading.set(false);
    }
  }

  focusIsland(index: number): void {
    const links = this.islands();
    links[(index + links.length) % links.length].nativeElement.focus();
    this.game.chime(440);
  }

  open(database: Database): void {
    void this.router.navigate(['/databases', database.name]);
  }

  async created(database: Database, team: string | null): Promise<void> {
    this.creating.set(false);
    // Open it only if its team is still the one shown; otherwise the name could be another team's.
    if (team === this.session.teamId()) await this.router.navigate(['/databases', database.name]);
    else void this.load();
  }
}
