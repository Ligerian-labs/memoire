import { Component, input, model, signal } from '@angular/core';
import { ControlContainer, FormsModule, NgForm } from '@angular/forms';
import { Icon } from '../../ui/icon';

@Component({
  selector: 'app-credentials',
  imports: [FormsModule, Icon],
  viewProviders: [{ provide: ControlContainer, useExisting: NgForm }],
  template: `
    <label class="field">
      <span>Email</span>
      <div class="entry">
        <app-icon name="mail" />
        <input
          type="email"
          name="email"
          [autocomplete]="registering() ? 'email' : 'username'"
          placeholder="you@example.com"
          required
          [(ngModel)]="email"
        />
      </div>
    </label>
    <div class="field">
      <label for="password">Password</label>
      <div class="entry">
        <app-icon name="lock" />
        <input
          id="password"
          [type]="visible() ? 'text' : 'password'"
          name="password"
          [autocomplete]="registering() ? 'new-password' : 'current-password'"
          [minlength]="registering() ? 12 : null"
          [placeholder]="registering() ? 'Choose a password' : 'Enter your password'"
          required
          [(ngModel)]="password"
        />
        <button
          type="button"
          [attr.aria-label]="visible() ? 'Hide password' : 'Show password'"
          (click)="visible.set(!visible())"
        >
          <app-icon [name]="visible() ? 'closed' : 'eye'" />
        </button>
      </div>
      @if (registering()) {
        <small>At least 12 characters.</small>
      }
    </div>
  `,
  styles: `
    :host {
      display: grid;
      gap: 18px;
    }
    .field {
      gap: 7px;
      min-width: 0;
    }
    .field > span,
    .field > label {
      font: 23px/1 var(--pixel);
      letter-spacing: 0.03em;
      color: #efeaff;
    }
    .entry {
      position: relative;
      display: flex;
      align-items: center;
      color: #ab9adc;
    }
    .entry > app-icon {
      position: absolute;
      font-size: 18px;
      left: 15px;
      pointer-events: none;
    }
    .entry:focus-within {
      color: var(--gold);
    }
    .entry input {
      width: 100%;
      height: 50px;
      border: 2px solid #695893;
      background: #0e0b2a;
      box-shadow: inset 0 3px #070621;
      padding-left: 46px;
      font: 15px var(--mono);
    }
    #password {
      padding-right: 44px;
    }
    .entry input:focus {
      border-color: var(--focus);
    }
    input::placeholder {
      color: #9991b9;
      opacity: 1;
    }
    button {
      display: grid;
      place-items: center;
      position: absolute;
      right: 4px;
      background: none;
      border: 0;
      color: #b8ade1;
      cursor: pointer;
      width: 40px;
      height: 40px;
      font-size: 19px;
    }
    button:hover {
      color: var(--gold);
    }
    @media (max-width: 600px) {
      :host {
        gap: 12px;
      }
      .entry input {
        font: 16px var(--sans);
        height: 46px;
        padding-left: 38px;
      }
      .entry > app-icon {
        left: 12px;
        font-size: 16px;
      }
      .field {
        gap: 5px;
      }
    }
    @media (max-width: 359px) {
      input::placeholder {
        font-size: 13px;
      }
    }
  `,
})
export class Credentials {
  readonly email = model.required<string>();
  readonly password = model.required<string>();
  readonly registering = input(false);
  readonly visible = signal(false);
}
