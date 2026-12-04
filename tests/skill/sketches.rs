//! The sketches in `skill/SKILL.md`, compiled and run by `tests/skill.rs`.

use telegram_laravel::prelude::*;

use serde::{Deserialize, Serialize}; // serde with the "derive" feature

#[derive(Default, Serialize, Deserialize)]
pub struct Counter {
    count: u32,
}

#[derive(Serialize, Deserialize)]
pub enum CounterAction {
    Add,
}

impl CallbackData for CounterAction {
    const PREFIX: &'static str = "counter";
}

impl Menu for Counter {
    const NAME: &'static str = "counter";
    type Action = CounterAction;

    fn render(&self) -> View<CounterAction> {
        View::new(format!("Count: {}", self.count)).row([action("+1", CounterAction::Add)])
    }

    async fn tap(&mut self, _ctx: Context, action: CounterAction) -> laravel::Result<MenuFlow> {
        match action {
            CounterAction::Add => self.count += 1,
        }

        Ok(MenuFlow::Stay)
    }
}

#[derive(Default, Serialize, Deserialize)]
pub struct Signup {
    step: Step,
    name: String,
}

#[derive(Default, Serialize, Deserialize)]
enum Step {
    #[default]
    Name,
    Email,
}

impl Conversation for Signup {
    const NAME: &'static str = "signup";

    async fn start(&mut self, ctx: Context) -> laravel::Result<Flow> {
        ctx.reply("What's your name?").await?;

        Ok(Flow::Wait)
    }

    async fn handle(&mut self, ctx: Context) -> laravel::Result<Flow> {
        let text = ctx.text().unwrap_or_default();

        match self.step {
            Step::Name => {
                self.name = text.to_owned();
                self.step = Step::Email;
                ctx.reply("And your email?").await?;
                Ok(Flow::Wait)
            }
            Step::Email => {
                ctx.reply(format!("Thanks, {}!", self.name)).await?;
                Ok(Flow::End)
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
pub enum Vote {
    Yes,
    No,
}

impl CallbackData for Vote {
    const PREFIX: &'static str = "vote";
}

pub async fn ask(ctx: Context) -> laravel::Result<()> {
    let keyboard = Keyboard::new().row([Button::data("Yes", Vote::Yes), Button::data("No", Vote::No)]);
    ctx.reply("Ship it?").keyboard(keyboard).await?;

    Ok(())
}

pub async fn vote(ctx: Context, vote: Vote) -> laravel::Result<()> {
    let answer = match vote {
        Vote::Yes => "Shipping it.",
        Vote::No => "Holding it.",
    };

    ctx.edit(answer).await
}
