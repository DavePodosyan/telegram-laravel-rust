use telegram_laravel::{Context, Next};

/// The name of the person talking to the bot, set for every handler.
#[derive(Clone)]
pub struct DemoUser {
    pub name: String,
}

pub async fn remember_user(ctx: Context, next: Next) -> laravel::Result<()> {
    let name = ctx.from()?.first_name.clone();

    ctx.set(DemoUser { name });

    next.run(ctx).await
}
