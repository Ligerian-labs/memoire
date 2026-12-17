import { Component, inject, signal } from '@angular/core';
import { DatePipe } from '@angular/common';
import { FormsModule } from '@angular/forms';
import { RouterLink } from '@angular/router';
import { Api } from '../../api/api';
import { describe } from '../../messages';
import type { Plan } from './billing';

interface Account {
  id: string;
  email: string;
  plan: Plan;
  paid: Plan;
  active: number;
  customer: string | null;
  status: string | null;
  complimentary: Plan;
}
interface Promotion {
  id: string;
  code: string;
  amount: string;
  duration: string;
  plan: string;
  expires_at: number | null;
  used: number;
  max_redemptions: number | null;
  active: boolean;
}
const path = '/v1/memoire/admin/';
@Component({
  selector: 'app-admin',
  imports: [FormsModule, RouterLink, DatePipe],
  templateUrl: './admin.html',
  styleUrl: './billing.css',
})
export class Admin {
  private readonly http = inject(Api).http;
  readonly accounts = signal<Account[]>([]);
  readonly discounts = signal<Promotion[]>([]);
  readonly ready = signal(false);
  readonly error = signal('');
  readonly message = signal('');
  readonly busy = signal(false);
  stripe = false;
  test = false;
  query = '';
  lastQuery = '';
  more = false;
  next: string | null = null;
  code = '';
  kind = 'percent';
  amount: number | null = null;
  plan: Plan | null = null;
  duration = 'once';
  expires = '';
  max: number | null = null;

  constructor() {
    void this.run(async () => {
      await this.search();
      this.ready.set(true);
      if (this.stripe) await this.list();
    });
  }
  async run(work: () => Promise<void>) {
    if (this.busy()) return;
    this.busy.set(true);
    this.error.set('');
    this.message.set('');
    try {
      await work();
    } catch (e) {
      this.error.set(describe(e));
    } finally {
      this.busy.set(false);
    }
  }
  async search(more = false) {
    const q = more ? this.lastQuery : this.query.trim();
    const rows = await this.http.request<{
      items: Account[];
      more: boolean;
      stripe: boolean;
      test: boolean;
    }>('GET', path + 'accounts', undefined, {
      q,
      after: more ? this.accounts().at(-1)?.id : undefined,
    });
    this.stripe = rows.stripe;
    this.test = rows.test;
    this.lastQuery = q;
    this.more = rows.more;
    this.accounts.set(more ? [...this.accounts(), ...rows.items] : rows.items);
  }
  find(more = false) {
    void this.run(() => this.search(more));
  }
  save(a: Account, choice: string) {
    if (a.complimentary === choice) return;
    const action =
      choice === 'free' ? 'Revoke complimentary access' : 'Grant complimentary ' + choice;
    if (!confirm(action + ' for ' + a.email + '? Stripe billing will stay unchanged.')) return;
    void this.run(async () => {
      await this.http.request('POST', path + 'accounts/' + a.id + '/grant', { plan: choice });
      this.message.set('Updated access for ' + a.email + '.');
      this.query = this.lastQuery;
      await this.search();
    });
  }
  async list(after: string | null = null) {
    const page = await this.http.request<{ items: Promotion[]; next: string | null }>(
      'GET',
      path + 'discounts',
      undefined,
      { after },
    );
    this.next = page.next;
    this.discounts.set(after ? [...this.discounts(), ...page.items] : page.items);
  }
  loadCodes(more = false) {
    void this.run(() => this.list(more ? this.next : null));
  }
  create() {
    const percent = this.kind === 'percent';
    const amount = this.amount ?? 0;
    const expires = this.expires ? Math.floor(Date.parse(this.expires) / 1000) : null;
    if (
      !/^[a-z0-9]{1,64}$/i.test(this.code) ||
      amount <= 0 ||
      (percent && (!Number.isInteger(amount) || amount > 100)) ||
      (expires !== null && !(expires > Date.now() / 1000)) ||
      (this.max !== null && (!Number.isInteger(this.max) || this.max < 1))
    ) {
      this.error.set('Check the code, amount, expiry and redemption limit.');
      return;
    }
    void this.run(async () => {
      const result = await this.http.request<{ code: string }>('POST', path + 'discounts', {
        code: this.code,
        percent: percent ? amount : null,
        cents: percent ? null : Math.round(amount * 100),
        duration: this.duration,
        plan: this.plan,
        expires_at: expires,
        max_redemptions: this.max,
      });
      this.message.set('Created ' + result.code + ' in Stripe.');
      this.code = '';
      this.amount = null;
      await this.list();
    });
  }
  disable(p: Promotion) {
    if (confirm('Disable ' + p.code + ' in Stripe for future redemptions?')) {
      void this.run(async () => {
        await this.http.request('POST', path + 'discounts/' + p.id + '/disable', {});
        this.message.set('Disabled ' + p.code + '.');
        await this.list();
      });
    }
  }
}
