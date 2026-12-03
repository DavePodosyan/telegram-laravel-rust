use laravel::container::singleton;

/// Words the bot greets people with.
pub struct Greeter;

impl Greeter {
    pub fn greet(&self, name: &str) -> String {
        format!("Hello, {name}!")
    }
}

#[singleton]
async fn greeter() -> laravel::Result<Greeter> {
    Ok(Greeter)
}
