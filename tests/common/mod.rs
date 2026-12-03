use laravel::foundation::ApplicationBuilder;
use laravel::testing::prelude::*;
use telegram_laravel::TelegramServiceProvider;

pub fn configure(provider: TelegramServiceProvider) -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(provider);
        })
}
