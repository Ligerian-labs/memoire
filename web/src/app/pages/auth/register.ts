import { Component, DestroyRef, inject, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { RouterLink } from '@angular/router';
import { Api } from '../../api/api';
import { describe } from '../../messages';
import { Icon } from '../../ui/icon';
import { Credentials } from './credentials';
import { TitleScreen } from './title-screen';

@Component({
  selector: 'app-register',
  imports: [FormsModule, RouterLink, Credentials, Icon],
  styleUrl: './auth.css',
  template: `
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
  `,
})
export class Register {
  private readonly destroy = inject(DestroyRef);
  private readonly title = inject(TitleScreen);
  private readonly api = inject(Api);
  email = '';
  password = '';
  readonly busy = signal(false);
  readonly error = signal('');
  readonly sentTo = signal('');

  async submit(): Promise<void> {
    if (this.busy()) return;
    const address = this.email.trim();
    this.busy.set(true);
    this.error.set('');
    try {
      await this.api.identity.register(address, this.password);
      this.password = '';
      if (this.destroy.destroyed) return;
      await this.title.launch('mail');
      this.sentTo.set(address);
    } catch (error) {
      this.error.set(describe(error));
    } finally {
      this.busy.set(false);
    }
  }
}
