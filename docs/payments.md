# Payments

A bot can sell digital goods and services for Telegram Stars. The person pays inside Telegram: the bot sends an invoice, Telegram asks the bot to confirm just before it charges, then sends the bot a message saying the payment went through.

Only Telegram Stars (currency `XTR`) are supported. Payments through card providers, which need a provider token and shipping details, aren't supported yet.

## The payload

Every invoice carries a payload that comes back with the confirmation and the payment, so the bot knows what was bought. With a typed payload, it's a Rust value, written like [typed button data](buttons.md#typed-button-data):

```rust
use serde::{Deserialize, Serialize};
use telegram_laravel::prelude::*;

#[derive(Serialize, Deserialize)]
pub enum Order {
    Pro,
    Credits(u32),
}

impl Payload for Order {
    const PREFIX: &'static str = "order";
}
```

It uses the same compact text format as button data, with the same rules for keeping old values working, but may take up to Telegram's 128 bytes instead of 64. A value that doesn't fit fails when the invoice is sent, with its size; store the details and put their id in the payload instead. Payload prefixes are their own namespace: a payload type and a button type can share a prefix.

## Sending an invoice

```rust
pub async fn buy(ctx: Context) -> laravel::Result<()> {
    ctx.invoice("Pro plan", "30 days of Pro", &Order::Pro, 250).await?;

    Ok(())
}
```

`ctx.invoice(title, description, &payload, stars)` sends an invoice for that many Stars to the update's chat, in its forum topic if it has one. Chain `.photo(url)` to show a picture, or `.keyboard(keyboard)` to add inline buttons under Telegram's pay button. Outside a handler, send one to any chat, or create a link that opens the invoice anywhere:

```rust
telegram.invoice(chat_id, "Pro plan", "30 days of Pro", &Order::Pro, 250).await?;

let link = telegram.invoice_link("Pro plan", "30 days of Pro", &Order::Pro, 250).await?;
```

## Checking before the charge

When the person taps pay, Telegram sends a pre-checkout query and waits up to 10 seconds for the bot to approve or decline it. Register a check with `bot.pre_checkout`:

```rust
pub fn routes(bot: &mut Bot) {
    bot.command("buy", shop::buy);
    bot.pre_checkout(shop::check);
    bot.paid(shop::deliver);
}
```

```rust
pub async fn check(_: Context, order: Order) -> laravel::Result<()> {
    if sold_out(&order) {
        return Err(decline("Sold out, sorry"));
    }

    Ok(())
}
```

The package answers the query, exactly once, from what the check returns:

| The check | Answer |
| --- | --- |
| returns `Ok(())` | Approved. |
| returns `Err(decline(reason))` | Declined. Telegram shows the person `reason`, or the generic reason below when `reason` is blank. |
| returns any other error, or panics | Declined with "Something went wrong. Please try again." The error is reported like any failed handler. |
| runs longer than 8 seconds | Stopped and declined with the same generic reason. The error "The pre-checkout check took longer than 8 seconds" is reported. |

Keep the check quick: look up stock or limits, nothing slow. The 8 seconds leave room for the answer inside Telegram's 10. Grant what was bought after the payment, in the `paid` route, not here.

The answer goes out at once: it skips [pacing](running.md#pacing) waits, and a `429` from Telegram isn't retried, since a late answer is worthless. It still counts toward the bot's limit of 30 calls a second.

A pre-checkout query whose payload carries the prefix of a `pre_checkout` or `paid` route, but doesn't decode as the type of any such route with that prefix, is declined with "Something went wrong. Please try again." and a warning is logged: the bot couldn't check the payment, nor deliver it. This catches an invoice sent before its payload type changed incompatibly; see [changing a type](buttons.md#changing-a-type). Any other pre-checkout query that no route matches is approved without a check: when no `pre_checkout` route is registered, or no payment route claims the payload's prefix, or a route's `.when(..)` turned it down. When the bot has `pre_checkout` routes but none matched, a warning is logged. Pre-checkout routes match the way [typed button routes](routing.md#matching-rules) do: the first registered route whose type's prefix the payload carries, and that decodes, runs. Middleware registered before a route runs before it, and `.when(..)` narrows it.

## After the charge

Once Telegram has charged the person, it sends the bot a message with a `successful_payment`. Handle it with `bot.paid`:

```rust
pub async fn deliver(ctx: Context, order: Order) -> laravel::Result<()> {
    let payment = ctx.payment()?;

    grant(ctx.from()?.id, &order, &payment.telegram_payment_charge_id).await?;
    ctx.reply("Thanks! Pro is active.").await?;

    Ok(())
}
```

Like a [typed button route](buttons.md#routing), each payment route's handler takes `Context`, then the decoded payload, then up to 8 `Inject<T>` services, and the payload's type picks the route. `ctx.payload::<T>()` reads the payload of a pre-checkout query, a successful payment or a refund anywhere else. `ctx.payment()` is the `SuccessfulPayment`: `telegram_payment_charge_id`, `total_amount` in Stars, and the rest.

Telegram can deliver an update twice. [Duplicate-update protection](running.md#duplicate-updates) runs the paid route once for a payment, as long as the bot's processes share a cache store. A process that crashes after granting but before the update is marked handled can still run it again when Telegram resends it, so key what you grant on `telegram_payment_charge_id`, which is unique per payment, and skip a charge id you have already granted.

A `paid` handler that fails, by returning an error or panicking, is reported like any failed handler and isn't run again: the update is marked handled, so Telegram's resend is skipped. The person has still paid, so recover by hand. Attach the charge id to the error so the report says which payment it was:

```rust
use laravel::prelude::*;

let charge_id = &payment.telegram_payment_charge_id;
grant(ctx.from()?.id, &order, charge_id)
    .await
    .with_context(|| format!("granting payment `{charge_id}` failed"))?;
```

Then, from the reported error and the charge id, either finish granting what was bought, skipping it if the grant did go through, or give the Stars back with `telegram.refund(user_id, &charge_id)`.

## Refunds

Refund a payment with its charge id:

```rust
telegram.refund(user_id, &charge_id).await?;
```

Telegram then sends a message with a `refunded_payment`. Handle it with `bot.refunded(handler)` to take back what was granted; the handler takes the refunded payload after `Context`, and `ctx.message()` has the `refunded_payment` with its `telegram_payment_charge_id`.

## Where payment updates go

Pre-checkout queries and payment messages go only to payment routes: never to menus, conversations, other routes such as `bot.update(..)`, or the fallback. A person in the middle of a [conversation](conversations.md) can pay without the conversation seeing the payment, and it stays as it was. A `paid` or `refunded` handler may still start or end the payer's conversation with `ctx.start(..)` or `ctx.end_conversation()`, such as starting an onboarding flow after a purchase; it runs under the person's [lock](conversations.md#one-update-at-a-time), like a menu tap. `.ends_conversation()` and `.description(..)` have no effect on payment routes.

A successful payment that no `paid` route matches is logged at `warn` ("A Telegram payment reached no paid route"), since someone was charged and nothing delivered it. A refund that no `refunded` route matches is logged at `debug`: refunds are usually the bot's own, through `telegram.refund`. Either is otherwise ignored.

Two routes of the same kind (`pre_checkout`, `paid` or `refunded`) can't use one prefix for different payload types: registering the second panics when the bot starts. The same type may have several routes of one kind, narrowed with `.when(..)`, and routes of different kinds may share a prefix.

## Payment support

Telegram requires bots that take payments to answer `/paysupport`, so people can get help with a purchase. Register a command for it:

```rust
bot.command("paysupport", support::show).description("Help with a purchase");
```

## Testing

Simulate the payment flow with `pre_checkout`, `successful_payment` and `refunded_payment`, and check the answer with `assert_approved` and `assert_declined`:

```rust
#[laravel::test]
async fn sold_out_orders_are_declined(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().pre_checkout(Order::Pro, 250).await;

    telegram.assert_declined("Sold out, sorry");
}

#[laravel::test]
async fn paying_activates_pro(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().successful_payment(Order::Pro, 250).await;

    telegram.assert_sent("sendMessage", |p| p["text"] == "Thanks! Pro is active.");
}
```

| Method | Effect |
| --- | --- |
| `pre_checkout(payload, stars)` | A pre-checkout query from the sender for `stars` Stars carrying `payload`. |
| `successful_payment(payload, stars)` | A message in the sender's chat with a `successful_payment`. |
| `refunded_payment(payload, stars)` | A message in the sender's chat with a `refunded_payment`. |
| `assert_approved()` | Some `answerPreCheckoutQuery` approved a query. |
| `assert_declined(reason)` | Some `answerPreCheckoutQuery` declined a query with this reason. |

The currency is `XTR`, and a payment's `telegram_payment_charge_id` is `charge-<update_id>`, so `update_id(42)` gives `charge-42`. A check that fails with an error other than `decline` fails the test, as any handler error does; call `allow_errors()` to see the decline instead.
