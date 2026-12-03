use telegram_laravel::{Context, Next};

/// The name of the person talking to the bot, set for every update that has a sender.
#[derive(Clone)]
pub struct DemoUser {
    pub name: String,
}

pub async fn remember_user(ctx: Context, next: Next) -> laravel::Result<()> {
    if let Ok(user) = ctx.from() {
        ctx.set(DemoUser {
            name: user.first_name.clone(),
        });
    }

    next.run(ctx).await
}
