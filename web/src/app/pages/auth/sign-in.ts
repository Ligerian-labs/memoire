import { Component, inject, input, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { Router, RouterLink } from '@angular/router';
import { safeNext } from '../../guards';
import { describe } from '../../messages';
import { SessionStore } from '../../session';
import { Icon } from '../../ui/icon';
import { Credentials } from './credentials';
import { TitleScreen } from './title-screen';

@Component({
  selector: 'app-sign-in',
  imports: [TitleScreen, FormsModule, RouterLink, Credentials, Icon],
  styleUrl: './auth.css',
  template: `
    <app-title-screen>
      <h1>Welcome back</h1>
      @if (session.restoreError(); as failure) {
        <p class="alert" role="alert">
          Could not reach your session: {{ explain(failure) }}
          <button class="btn small" type="button" (click)="retry()" [disabled]="busy()">
            Retry
          </button>
        </p>
      }
      <form (ngSubmit)="submit()">
        <app-credentials [(email)]="email" [(password)]="password" />
        @if (error()) {
          <p class="alert" role="alert">{{ error() }}</p>
        }
        <button class="btn primary" type="submit" [disabled]="busy()">
          {{ busy() ? 'Signing in…' : 'Sign in' }} <app-icon name="arrow" />
        </button>
      </form>
      <p class="switch">No account yet? <a routerLink="/register">Create one</a></p>
    </app-title-screen>
  `,
})
export class SignIn {
  readonly session = inject(SessionStore);
  readonly explain = describe;
  private readonly router = inject(Router);
  readonly next = input<string>();
  email = '';
  password = '';
  readonly busy = signal(false);
  readonly error = signal('');

  async retry(): Promise<void> {
    // One request at a time: a late answer to Retry must not undo a sign-in.
    if (this.busy()) return;
    this.busy.set(true);
    try {
      await this.session.restore();
      if (this.session.user()) await this.router.navigateByUrl(safeNext(this.next()));
    } catch {
      /* restoreError shows it */
    } finally {
      this.busy.set(false);
    }
  }

  async submit(): Promise<void> {
    if (this.busy()) return;
    this.busy.set(true);
    this.error.set('');
    try {
      await this.session.signIn(this.email.trim(), this.password);
      this.password = '';
      await this.router.navigateByUrl(safeNext(this.next()));
    } catch (error) {
      this.error.set(describe(error));
    } finally {
      this.busy.set(false);
    }
  }
}
