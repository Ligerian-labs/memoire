import { Component, inject, signal } from '@angular/core';
import { Router, RouterLink, RouterLinkActive, RouterOutlet } from '@angular/router';
import { Api } from '../../api/api';
import { GameControls } from '../../ui/game-controls';
import { Icon } from '../../ui/icon';
import { describe } from '../../messages';
import { SessionStore } from '../../session';

@Component({
  selector: 'app-shell',
  imports: [RouterOutlet, RouterLink, RouterLinkActive, GameControls, Icon],
  styleUrl: './shell.css',
  template: `
    <nav class="menu" aria-label="Main">
      <a class="brand" routerLink="/databases"><img src="favicon.svg" alt="" />memoire</a>

      <label class="team">
        <span class="sr-only">Team</span>
        <select
          #picker
          (change)="switchTeam(picker)"
          [disabled]="switching()"
          data-testid="team-switch"
        >
          @if (!session.teamId()) {
            <option value="" disabled selected>No team selected</option>
          }
          @for (team of session.teams(); track team.id) {
            <option [value]="team.id" [selected]="team.id === session.teamId()">
              {{ team.name }}
            </option>
          }
        </select>
      </label>
      <a
        class="btn new-team"
        aria-label="New team"
        title="New team"
        routerLink="/teams/new"
        routerLinkActive="on"
        ><app-icon name="plus"
      /></a>

      @if (error()) {
        <p class="alert" role="alert">{{ error() }}</p>
      }
      <ul class="links">
        <li>
          <a routerLink="/databases" routerLinkActive="on"><app-icon name="database" />Databases</a>
        </li>
        <li>
          <a routerLink="/memory" routerLinkActive="on" ariaCurrentWhenActive="page"
            ><app-icon name="orbit" />Team memory</a
          >
        </li>
        <li>
          <a routerLink="/machines" routerLinkActive="on"
            ><app-icon name="key" />Machines and API keys</a
          >
        </li>
        @if (hosted()) {
          <li><a routerLink="/billing" routerLinkActive="on">Billing</a></li>
        }
      </ul>
      <app-game-controls />
      <div class="me">
        <span class="email" [title]="session.user()?.email ?? ''">{{ session.user()?.email }}</span>
        <button class="btn small" type="button" (click)="signOut()">Sign out</button>
      </div>
    </nav>
    <div class="main"><router-outlet /></div>
  `,
})
export class Shell {
  readonly session = inject(SessionStore);
  private readonly router = inject(Router);
  readonly switching = signal(false);
  readonly hosted = signal(false);
  constructor() {
    void inject(Api)
      .http.request<{ enabled: boolean }>('GET', '/v1/memoire/billing')
      .then((reply) => this.hosted.set(reply.enabled))
      .catch(() => this.hosted.set(true));
  }
  readonly error = signal('');

  async switchTeam(picker: HTMLSelectElement): Promise<void> {
    const id = picker.value;
    if (!id || id === this.session.teamId()) return;
    this.switching.set(true);
    this.error.set('');
    try {
      // Views name their own team on every request, so the old one stays safe until it closes.
      await this.session.selectTeam(id);
      await this.router.navigateByUrl('/databases');
    } catch (error) {
      this.error.set(describe(error));
      picker.value = this.session.teamId() ?? '';
    } finally {
      this.switching.set(false);
    }
  }

  async signOut(): Promise<void> {
    this.error.set('');
    try {
      await this.session.signOut();
      await this.router.navigateByUrl('/sign-in');
    } catch (error) {
      this.error.set(`Not signed out: ${describe(error)}`);
    }
  }
}
