# Hosted billing

| Plan | Monthly price before applicable VAT | Active databases | Per database | Automatic Claude and Codex context |
| --- | ---: | ---: | ---: | --- |
| Free | €0 | 1 | 30 MiB | No |
| Pro | €5 | 5 | 1 GiB | No |
| Ultra | €19.99 | Unlimited | Unlimited | Yes |

## Who pays

A personal subscription covers all teams billed to that account. The team
creator pays while they hold the owner role. Otherwise the earliest current
owner assignment wins, breaking ties by assignment ID. Every member, machine
and key in the team uses that owner's plan. Switching teams does not create
another allowance. Only the signed-in user can manage their own subscription
in **Billing**. The Stripe portal handles plan changes and cancellations.

Every active persistent or burstable database counts, including the database
used for memory. Expiry or deletion releases the slot. There is no separate
charge for snapshots or individual memories. Manual memory and graph tools
are available on every plan. The bundled CLI checks entitlement for the
automatic hook. Older or custom clients can still compose the manual APIs.
Update the CLI when enabling billing.

Existing accounts start on Free. The gateway never deletes data to enforce a
plan. If the owner has too many active databases, writes stop across those
teams until the count is back within quota. An oversized file blocks writes
to that database. Reads, exports and database deletion remain available.
Normal scratch expiry and snapshot retention continue. Import and restore
must fit the new plan. SQLite limits logical database pages, excluding transient
WAL files. Displayed disk usage can include WAL. Ultra removes the plan caps.
Host capacity, SQLite limits, request timeouts, catalog stream and payload
budgets and configured storage ceilings still apply.

## Enable on the gateway

Keep a single gateway writer for the SQLite volume. Deploy the new gateway
and matching catalog guest together. Migration 3 adds billing, discount retry counters and grant history
without modifying any SQLite database. The gateway checks current owner
assignments and committed catalog events in PostgreSQL under the pinned
Merezha schema. Recheck these read contracts before upgrading Merezha.
Account admission takes a transaction advisory lock across the catalog append.
Keep the normal connection pool with room for both transactions. Inventory
over-limit accounts before enabling billing. Announce the change, then review
the affected accounts and grant any agreed complimentary access at cutover.

1. In a dedicated Stripe test environment create separate products for Pro
   and Ultra with **monthly EUR** recurring prices of 500 and 1999 cents,
   exclusive tax behavior and the appropriate product tax codes. Enable Stripe
   Tax and configure the applicable registrations. Enable the customer portal
   for these two prices, plan changes, payment details, invoices and cancellation
   at period end. Configure proration and payment failure rules there.
2. Register a Stripe snapshot webhook at
   `https://app.memoire.network/v1/memoire/billing/webhook`. Subscribe to
   `customer.subscription.created`, `customer.subscription.updated`,
   `customer.subscription.deleted`, `customer.subscription.paused`,
   `customer.subscription.resumed`, `invoice.paid`, `invoice.payment_failed`
   and `checkout.session.completed`. The client pins `2025-10-29.clover`.
3. Supply the following gateway environment settings and restart. Keep secrets
   in the deployment secret store. The admin list takes exact user IDs from
   an authenticated user session, never team IDs, emails or key IDs.

| Variable | Value |
| --- | --- |
| `MEREZHA_MODULES__MEMOIRE__BILLING` | `true` enables quotas. Defaults to false for self-hosting. |
| `MEREZHA_MODULES__MEMOIRE__MAX_DATABASE_BYTES` | Shared per-file and import safety ceiling. Defaults to 8 GiB with billing. Size this to the volume, leaving room for backups, concurrent imports and WAL. |
| `MEREZHA_MODULES__MEMOIRE__BILLING_ADMINS` | Comma-separated `usr_` IDs without spaces. Omit for no administrators. |
| `MEREZHA_MODULES__MEMOIRE__STRIPE` | `true` enables payments. Requires billing. |
| `MEMOIRE_BILLING_ORIGIN` | `https://app.memoire.network` without trailing slash. Loopback HTTP only for test keys. |
| `MEMOIRE_STRIPE_PRO_PRICE`, `MEMOIRE_STRIPE_ULTRA_PRICE` | Two distinct `price_` IDs in the same Stripe environment |
| `MEMOIRE_STRIPE_SECRET` | Server key for customers, prices, subscriptions, Checkout, portal, coupons and promotion codes |
| `MEMOIRE_STRIPE_WEBHOOK_SECRET` | Endpoint signing secret for the same environment |

4. In test mode confirm the Free limit with two teams. Open **Billing → Admin
   dashboard** with an allowlisted user. Search by email or user ID. Select a
   complimentary plan and save, then select **None** to revoke. Access is the
   higher of paid and complimentary plans. Grant changes are audited and never
   cancel or discount an invoice. No database contents are shown.
5. Under **Discount codes**, choose a unique alphanumeric code, percentage
   or EUR amount, eligible products and duration. Expiry and total redemption
   cap are optional. Creating a code creates a product-restricted Stripe coupon
   and a customer-facing promotion code. Redeem it in Checkout. Disabling it
   stops future redemptions. Existing discounts continue under their terms.
6. Verify test purchases, discounted totals, portal switches, scheduled
   cancellation, delivery retries and expiry before configuring live credentials
   and matching live products. Preserve the existing signup setting.

## Recovery

Only a verified webhook or a server-side Stripe subscription lookup can change
paid access. Returning from Checkout and pressing **Refresh** both request
a fresh subscription lookup. The gateway
refreshes from Stripe for the customer already bound to the account, so retries
and older event payloads are safe. Active or trialing subscriptions grant their
known price through the current item period. Other statuses fall back to Free
unless a complimentary grant applies. This includes `past_due` during payment
retries. Update the payment method in Stripe and refresh once payment succeeds.

If a paid plan is missing, check the selected team's owner, Stripe mode, price IDs,
webhook deliveries, server clock and `memoire.stripe_failed` logs. Resend the
event after correcting delivery. If payments must stop, disable `stripe` and
restart. This also pauses webhook sync. Replay missed events after restoring it.
Disabling `billing` restores the self-hosted limits and hook behavior. Neither
switch cancels Stripe subscriptions. Keep the additive migration on rollback.

See [Checkout](https://docs.stripe.com/api/checkout/sessions/create),
[subscriptions](https://docs.stripe.com/billing/subscriptions/webhooks),
[promotion codes](https://docs.stripe.com/api/promotion_codes/create) and
[signature verification](https://docs.stripe.com/webhooks/signature).
