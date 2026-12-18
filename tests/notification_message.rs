use serde::{Deserialize, Serialize};
use telegram_laravel::testing::__validate_message;
use telegram_laravel::{Button, CallbackData, Keyboard, TelegramMessage};

#[derive(Serialize, Deserialize)]
struct Show {
    id: String,
}

impl CallbackData for Show {
    const PREFIX: &'static str = "show";
}

trait ValidateForTest {
    fn validate_for_test(&self) -> laravel::Result<()>;
}

impl ValidateForTest for TelegramMessage {
    fn validate_for_test(&self) -> laravel::Result<()> {
        __validate_message(self)
    }
}

#[test]
fn text_message_carries_its_options() {
    let message = TelegramMessage::text("Paid").html().silent().no_preview().bot("admin");
    assert_eq!(message.body(), Some("Paid"));
    assert_eq!(message.method(), "sendMessage");
    assert_eq!(message.bot_name(), Some("admin"));
    assert!(message.is_silent());
    assert!(message.validate_for_test().is_ok());
}

#[test]
fn file_message_uses_the_caption_as_its_body() {
    let message = TelegramMessage::photo("https://example.com/cat.jpg").caption("Cat");
    assert_eq!(message.method(), "sendPhoto");
    assert_eq!(message.body(), Some("Cat"));
    assert_eq!(message.file(), Some("https://example.com/cat.jpg"));
}

#[test]
fn a_message_survives_serialization() {
    let message = TelegramMessage::document("file-id")
        .caption("<b>Report</b>")
        .html()
        .silent()
        .bot("admin")
        .keyboard(Keyboard::new().row([Button::url("Open", "https://example.com")]));
    let json = serde_json::to_string(&message).unwrap();
    let back: TelegramMessage = serde_json::from_str(&json).unwrap();
    assert_eq!(back.method(), "sendDocument");
    assert_eq!(back.body(), Some("<b>Report</b>"));
    assert_eq!(back.bot_name(), Some("admin"));
    assert!(back.is_silent());
    assert!(back.keyboard_markup().is_some());
    assert_eq!(
        serde_json::to_value(back.keyboard_markup()).unwrap(),
        serde_json::to_value(message.keyboard_markup()).unwrap()
    );
}

#[test]
fn check_rejects_a_keyboard_that_cant_be_built() {
    let message =
        TelegramMessage::text("Hi").keyboard(Keyboard::new().row([Button::data("Show", Show { id: "x".repeat(100) })]));
    let error = message.validate_for_test().unwrap_err().to_string();
    assert!(error.contains("64-byte limit"), "{error}");
}

#[test]
fn check_rejects_a_file_from_disk() {
    let message = TelegramMessage::photo(std::path::PathBuf::from("cat.jpg"));
    let error = message.validate_for_test().unwrap_err().to_string();
    assert!(error.contains("URL or file ID"), "{error}");
    assert!(error.contains("cat.jpg"), "{error}");
}

#[test]
fn check_rejects_options_that_dont_apply() {
    assert!(TelegramMessage::text("Hi").caption("x").validate_for_test().is_err());
    assert!(TelegramMessage::photo("id").no_preview().validate_for_test().is_err());
}
