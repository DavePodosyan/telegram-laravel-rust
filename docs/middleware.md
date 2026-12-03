# Middleware

Middleware runs before a handler and decides whether it runs. It takes the `Context` and `Next`, then calls `next.run(ctx)` to continue, or returns to stop:

```rust
use telegram_laravel::{Context, Next};

use crate::models::User;

pub async fn auth(ctx: Context, next: Next) -> laravel::Result<()> {
    let user = User::for_telegram(ctx.from()?.id).await?;

    if user.is_blocked() {
        return Ok(());
    }

    ctx.set(user);

    next.run(ctx).await
}
```

This is modelled on Laravel Rust's `#[middleware]`, but it takes no attribute, and `Context` comes first, with services after `Next`. Like a [handler](handlers.md), middleware may take up to 8 `Inject<T>` services after `Next`, and returns `laravel::Result<()>` or `()`:

```rust
use laravel::prelude::*;
use telegram_laravel::{Context, Next};

use crate::services::RateLimiter;

pub async fn throttle(ctx: Context, next: Next, limiter: Inject<RateLimiter>) -> laravel::Result<()> {
    if limiter.too_many(ctx.from()?.id).await? {
        ctx.reply("Slow down a little.").await?;

        return Ok(());
    }

    next.run(ctx).await
}
```

A middleware with any other shape doesn't compile, and the error says it `isn't a Telegram middleware` and what middleware may take.

## Order

Middleware runs in registration order, outermost first. With `first` and `second` registered in that order, an update runs `first`, then `second`, then the handler. Code after `next.run(ctx).await` runs on the way back out, in reverse order.

Middleware runs only for updates that matched a route, including the fallback.

## Passing values to the handler

`ctx.set(value)` stores a value by its type, and `ctx.get::<T>()` reads it in later middleware and the handler:

```rust
use telegram_laravel::Context;

use crate::models::User;

pub async fn profile(ctx: Context) -> laravel::Result<()> {
    let user = ctx.get::<User>()?;

    ctx.reply(format!("You are {}.", user.name)).await?;

    Ok(())
}
```

A value replaces any earlier value of the same type. The type must be `Clone + Send + Sync + 'static`, and `get` returns a clone. When nothing set the type, `get` fails with an error naming it:

```text
No `app::models::User` was set on this Telegram context. Set it in a middleware with ctx.set(value).
```

## Registering middleware

`bot.middleware(m)` applies to every route registered after it, and `bot.middleware(m).group(|bot| ...)` applies only to the routes inside the group. See [routing](routing.md).

See [testing](testing.md) to run middleware through simulated updates.
