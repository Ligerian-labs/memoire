import { Component, inject, signal } from '@angular/core';
import { ActivatedRoute, RouterLink } from '@angular/router';
import { Api } from '../../api/api';
import { describe } from '../../messages';
import { SessionStore } from '../../session';

export type Plan = 'free' | 'pro' | 'ultra';
interface Summary {
  enabled: boolean;
  admin: boolean;
  manages: boolean;
  plan: Plan;
  paid: Plan;
  complimentary: Plan;
  active: number;
  max_databases: number | null;
  customer: boolean;
  status: string | null;
  checkout: boolean;
}

@Component({
  selector: 'app-billing',
  imports: [RouterLink],
  templateUrl: './billing.html',
  styleUrl: './billing.css',
})
export class Billing {
  private readonly http = inject(Api).http;
  readonly session = inject(SessionStore);
  readonly returned = inject(ActivatedRoute).snapshot.queryParamMap.get('checkout') === 'success';
  readonly account = signal<Summary | null>(null);
  readonly busy = signal(false);
  readonly error = signal('');
  readonly plans = [
    {
      id: 'free',
      name: 'Free',
      price: '€0',
      count: '1 active database',
      size: '30 MiB per database',
    },
    {
      id: 'pro',
      name: 'Pro',
      price: '€5',
      count: '5 active databases',
      size: '1 GiB per database',
    },
    {
      id: 'ultra',
      name: 'Ultra',
      price: '€19.99',
      count: 'Unlimited databases',
      size: 'Unlimited database size',
    },
  ] as const;

  constructor() {
    void this.load(this.returned);
  }
  async load(refresh = true) {
    this.busy.set(true);
    this.error.set('');
    try {
      this.account.set(
        await this.http.request<Summary>(
          refresh ? 'POST' : 'GET',
          '/v1/memoire/billing' + (refresh ? '/refresh' : ''),
          refresh ? {} : undefined,
          undefined,
          this.session.teamId(),
        ),
      );
    } catch (e) {
      // A failed Stripe lookup on return need not hide the stored plan.
      if (refresh && !this.account()) await this.load(false);
      this.error.set(describe(e));
    } finally {
      this.busy.set(false);
    }
  }

  async open(plan?: Plan) {
    this.busy.set(true);
    this.error.set('');
    try {
      const { url } = await this.http.request<{ url: string }>(
        'POST',
        '/v1/memoire/billing/' + (plan ? 'checkout' : 'portal'),
        plan ? { plan } : {},
      );
      location.assign(url);
    } catch (e) {
      this.error.set(describe(e));
    } finally {
      this.busy.set(false);
    }
  }
}
