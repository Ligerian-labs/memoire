import { Component, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { RouterLink } from '@angular/router';
import { Api } from '../../api/api';
import { describe } from '../../messages';
import { Icon } from '../../ui/icon';
import { Credentials } from './credentials';
import { TitleScreen } from './title-screen';

@Component({
  selector: 'app-register',
  imports: [TitleScreen, FormsModule, RouterLink, Credentials, Icon],
  styleUrl: './auth.css',
  template: `
    <app-title-screen>
      @if (sentTo(); as address) {
        <h1>Check your email</h1>
        <p>
          We sent a confirmation link to <strong>{{ address }}</strong>. Open it in this browser to
          finish creating your account.
        </p>
        <p class="switch"><a routerLink="/sign-in">Back to sign in</a></p>
      } @else {
        <h1>Create an account</h1>
        <form (ngSubmit)="submit()">
          <app-credentials [(email)]="email" [(password)]="password" [registering]="true" />
          @if (error()) {
            <p class="alert" role="alert">{{ error() }}</p>
          }
          <button class="btn primary" type="submit" [disabled]="busy()">
            {{ busy() ? 'Creating…' : 'Create account' }} <app-icon name="arrow" />
          </button>
        </form>
        <p class="switch">Already registered? <a routerLink="/sign-in">Sign in</a></p>
      }
    </app-title-screen>
  `,
})
export class Register {
  private readonly api = inject(Api);
  email = '';
  password = '';
  readonly busy = signal(false);
  readonly error = signal('');
  readonly sentTo = signal('');

  async submit(): Promise<void> {
    this.busy.set(true);
    this.error.set('');
    try {
      await this.api.identity.register(this.email.trim(), this.password);
      this.password = '';
      this.sentTo.set(this.email.trim());
    } catch (error) {
      this.error.set(describe(error));
    } finally {
      this.busy.set(false);
    }
  }
}
