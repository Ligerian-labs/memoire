import { Component, OnInit, inject, signal } from '@angular/core';
import { RouterLink } from '@angular/router';
import { describe } from '../../messages';
import { SessionStore } from '../../session';
import { TitleScreen } from './title-screen';

/** The landing of identity's verification link: `/auth/verify-email#token=…`. */
@Component({
  selector: 'app-verify-email',
  imports: [RouterLink],
  styleUrl: './auth.css',
  template: `
    <h1>Confirm your email</h1>
    @if (error()) {
      <p class="alert" role="alert">{{ error() }}</p>
      <p class="switch"><a routerLink="/sign-in">Go to sign in</a></p>
    } @else {
      <p class="muted">Confirming…</p>
    }
  `,
})
export class VerifyEmail implements OnInit {
  private readonly title = inject(TitleScreen);
  private readonly session = inject(SessionStore);
  readonly error = signal('');

  async ngOnInit(): Promise<void> {
    const token = new URLSearchParams(location.hash.slice(1)).get('token');
    // The token is single-use and secret: drop it from the address bar and history.
    history.replaceState(null, '', location.pathname);
    if (!token) {
      this.error.set('This link has no token. Open the link from the email again.');
      return;
    }
    try {
      await this.session.confirmEmail(token);
      await this.title.enter('/teams/new');
    } catch (error) {
      this.error.set(describe(error));
    }
  }
}
