use serde::{Deserialize, Serialize};
use telegram_laravel::prelude::*;

/// Two questions, then a summary: the smallest conversation worth reading.
#[derive(Default, Serialize, Deserialize)]
pub struct Survey {
    step: Step,
    name: String,
}

#[derive(Default, Serialize, Deserialize)]
enum Step {
    #[default]
    Name,
    Colour,
}

impl Conversation for Survey {
    const NAME: &'static str = "survey";

    async fn start(&mut self, ctx: Context) -> laravel::Result<Flow> {
        ctx.reply("What's your name?").await?;

        Ok(Flow::Wait)
    }

    async fn handle(&mut self, ctx: Context) -> laravel::Result<Flow> {
        let Some(text) = ctx.text() else {
            ctx.reply("Please answer with text.").await?;

            return Ok(Flow::Wait);
        };

        match self.step {
            Step::Name => {
                self.name = text.to_owned();
                self.step = Step::Colour;
                ctx.reply("What's your favourite colour?").await?;

                Ok(Flow::Wait)
            }
            Step::Colour => {
                ctx.reply(format!("Thanks! {} likes {}.", self.name, text)).await?;

                Ok(Flow::End)
            }
        }
    }
}
