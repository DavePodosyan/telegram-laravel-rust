# Installation

Add the crate to your application:

```shell
cargo add telegram-laravel
```

Register the service provider in `src/app.rs`, passing the function that declares your bot's handlers:

```rust
use laravel::Application;
use laravel::foundation::ApplicationBuilder;
use telegram_laravel::TelegramServiceProvider;

use crate::routes;

pub fn configure() -> ApplicationBuilder {
    Application::configure().with_providers(|providers| {
        providers.add(TelegramServiceProvider::routes(routes::telegram::routes));
    })
}
```

Create a bot with [@BotFather](https://t.me/BotFather) and add its settings to `.env`:

```ini
TELEGRAM_TOKEN=123456:ABC-DEF
TELEGRAM_WEBHOOK_SECRET=a-long-random-string
TELEGRAM_USERNAME=my_bot
```

`TELEGRAM_USERNAME` is optional. A missing token does not stop the application from booting, so tests and local tooling run without one.

Declare the bot's handlers in `src/routes/telegram.rs`:

```rust
use telegram_laravel::Bot;

pub fn routes(bot: &mut Bot) {
    // Handlers are declared here.
}
```

To run more than one bot, see [multiple bots](multiple-bots.md).
