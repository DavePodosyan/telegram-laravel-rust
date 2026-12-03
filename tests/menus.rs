mod common;
#[path = "common/outage.rs"]
mod outage;

use std::sync::Mutex;
use std::time::Duration;

use common::configure;
use laravel::cache;
use outage::Outage;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use telegram_laravel::testing::__conversation::ConversationKey;
use telegram_laravel::testing::prelude::*;
use telegram_laravel::{
    Bot, CallbackData, Context, Conversation, Ended, Flow, Menu, MenuButton, MenuFlow, Next, TelegramServiceProvider,
    View, action, open, start,
};

#[derive(Default)]
struct Calls(Mutex<Vec<String>>);

impl Calls {
    async fn push(entry: impl Into<String>) -> laravel::Result<()> {
        laravel::resolve::<Calls>().await?.0.lock().unwrap().push(entry.into());

        Ok(())
    }

    async fn all() -> Vec<String> {
        laravel::resolve::<Calls>().await.unwrap().0.lock().unwrap().clone()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
enum Lang {
    #[default]
    En,
    De,
}

impl Lang {
    fn name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::De => "Deutsch",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
enum Screen {
    #[default]
    Main,
    Languages,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Settings {
    lang: Lang,
    screen: Screen,
}

#[derive(Serialize, Deserialize)]
enum SettingsAction {
    Languages,
    Pick(Lang),
    Back,
    Done,
    Remove,
    Fail,
    Rename,
    RenameThenFail,
    Cancel,
    Toast,
}

impl CallbackData for SettingsAction {
    const PREFIX: &'static str = "settings";
}

impl Menu for Settings {
    const NAME: &'static str = "settings";

    type Action = SettingsAction;

    fn render(&self) -> View<SettingsAction> {
        match self.screen {
            Screen::Main => View::new(format!("Language: {}", self.lang.name()))
                .row([action("Language", SettingsAction::Languages)])
                .row([action("Done", SettingsAction::Done)])
                .row([
                    action("Rename", SettingsAction::Rename),
                    action("Cancel", SettingsAction::Cancel),
                    action("Rename and fail", SettingsAction::RenameThenFail),
                ]),
            Screen::Languages => View::new("Pick a language")
                .row([
                    action("English", SettingsAction::Pick(Lang::En)),
                    action("Deutsch", SettingsAction::Pick(Lang::De)),
                ])
                .row([
                    action("Back", SettingsAction::Back),
                    MenuButton::url("Help", "https://example.com"),
                ]),
        }
    }

    async fn tap(&mut self, ctx: Context, action: SettingsAction) -> laravel::Result<MenuFlow> {
        Calls::push("tap").await?;

        match action {
            SettingsAction::Languages => self.screen = Screen::Languages,
            SettingsAction::Pick(lang) => self.lang = lang,
            SettingsAction::Back => self.screen = Screen::Main,
            SettingsAction::Done => return Ok(MenuFlow::Close),
            SettingsAction::Remove => return Ok(MenuFlow::Delete),
            SettingsAction::Fail => {
                self.lang = Lang::De;

                return Err(laravel::abort_with(500, "tap failed"));
            }
            SettingsAction::Rename => ctx.start(Rename::default()).await?,
            SettingsAction::RenameThenFail => {
                ctx.start(Rename::default()).await?;

                return Err(laravel::abort_with(500, "tap failed"));
            }
            SettingsAction::Cancel => ctx.end_conversation().await?,
            SettingsAction::Toast => ctx.answer_callback().text("Saved").await?,
        }

        Ok(MenuFlow::Stay)
    }
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Tally {
    count: u32,
}

#[derive(Serialize, Deserialize)]
struct Add;

impl CallbackData for Add {
    const PREFIX: &'static str = "add";
}

impl Menu for Tally {
    const NAME: &'static str = "tally";

    type Action = Add;

    fn render(&self) -> View<Add> {
        View::new(format!("Count: {}", self.count)).row([action("Add", Add)])
    }

    async fn tap(&mut self, _: Context, _: Add) -> laravel::Result<MenuFlow> {
        let count = self.count;
        tokio::time::sleep(Duration::from_millis(50)).await;
        self.count = count + 1;

        Ok(MenuFlow::Stay)
    }
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Signup {
    answers: Vec<String>,
}

impl Conversation for Signup {
    const NAME: &'static str = "signup";
    const CAPTURES_EVERYTHING: bool = true;

    async fn start(&mut self, ctx: Context) -> laravel::Result<Flow> {
        ctx.reply("What's your name?").await?;

        Ok(Flow::Wait)
    }

    async fn handle(&mut self, ctx: Context) -> laravel::Result<Flow> {
        Calls::push("signup handled").await?;
        self.answers.push(ctx.text().unwrap_or_default().to_owned());

        Ok(Flow::Wait)
    }

    async fn ended(&mut self, _: Context, reason: Ended) -> laravel::Result<()> {
        Calls::push(format!("signup ended: {reason:?}")).await
    }
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Rename {
    name: String,
}

impl Conversation for Rename {
    const NAME: &'static str = "rename";

    async fn start(&mut self, ctx: Context) -> laravel::Result<Flow> {
        Calls::push("rename started").await?;
        ctx.reply("What should it be called?").await?;

        Ok(Flow::Wait)
    }

    async fn handle(&mut self, _: Context) -> laravel::Result<Flow> {
        Ok(Flow::End)
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Unregistered;

#[derive(Serialize, Deserialize)]
struct Nothing;

impl CallbackData for Nothing {
    const PREFIX: &'static str = "nothing";
}

impl Menu for Unregistered {
    const NAME: &'static str = "unregistered";

    type Action = Nothing;

    fn render(&self) -> View<Nothing> {
        View::new("Never shown")
    }

    async fn tap(&mut self, _: Context, _: Nothing) -> laravel::Result<MenuFlow> {
        Ok(MenuFlow::Stay)
    }
}

async fn catch_all(_: Context) -> laravel::Result<()> {
    Calls::push("catch-all").await
}

async fn logged(ctx: Context, next: Next) -> laravel::Result<()> {
    Calls::push("middleware").await?;

    next.run(ctx).await
}

fn routes(bot: &mut Bot) {
    bot.command("settings", open::<Settings>);
    bot.command("unregistered", open::<Unregistered>);
    bot.command("copycat", open::<Copycat>);
    bot.callback("", catch_all);
    bot.middleware(logged);
    bot.menu::<Settings>();
    bot.command("tally", open::<Tally>);
    bot.menu::<Tally>();
}

fn conversing_routes(bot: &mut Bot) {
    routes(bot);
    bot.command("signup", start::<Signup>);
    bot.conversation::<Signup>();
    bot.conversation::<Rename>();
}

fn app() -> Application {
    configure(TelegramServiceProvider::routes(routes))
        .with_services(|app| {
            app.instance(Calls::default());
        })
        .create()
}

async fn closed(_: Context, _: Next) -> laravel::Result<()> {
    Ok(())
}

fn guarded_routes(bot: &mut Bot) {
    bot.command("tally", open::<Tally>);
    bot.middleware(closed).group(|bot| {
        bot.menu::<Tally>();
    });
}

fn guarded() -> Application {
    configure(TelegramServiceProvider::routes(guarded_routes)).create()
}

fn conversing() -> Application {
    configure(TelegramServiceProvider::routes(conversing_routes))
        .with_services(|app| {
            app.instance(Calls::default());
        })
        .create()
}

fn outage(locks_work: bool) -> Application {
    configure(TelegramServiceProvider::routes(routes))
        .with_config(|config, _| {
            config
                .cache
                .add_store("outage", laravel::config::cache::StoreConfig::custom("outage"));
            config.cache.default = "outage".into();
        })
        .with_services(move |app| {
            app.instance(Calls::default());
            app.cache().extend("outage", move |_, _| async move {
                Ok(Outage {
                    locks_work,
                    memory: cache::MemoryStore::default(),
                })
            });
        })
        .create()
}

fn locks_down() -> Application {
    outage(false)
}

fn reads_down() -> Application {
    outage(true)
}

fn conversation_calls(calls: Vec<String>) -> Vec<String> {
    calls.into_iter().filter(|call| call != "middleware").collect()
}

#[derive(Serialize, Deserialize)]
struct Other;

impl CallbackData for Other {
    const PREFIX: &'static str = "settings";
}

async fn other(_: Context) {}

fn duplicate(bot: &mut Bot) {
    bot.callback_data::<Other, _>(other);
    bot.menu::<Settings>();
}

fn duplicate_app() -> Application {
    configure(TelegramServiceProvider::routes(duplicate)).create()
}

fn empty_keyboard(p: &Value) -> bool {
    p["reply_markup"]["inline_keyboard"] == json!([])
}

#[laravel::test(app = app)]
async fn opening_sends_the_rendered_menu(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/settings").await.assert_ok();

    telegram.assert_sent("sendMessage", |p| {
        let keyboard = &p["reply_markup"]["inline_keyboard"];

        p["text"] == "Language: English"
            && keyboard[0][0]["callback_data"] == "settings:Languages"
            && keyboard[1][0]["callback_data"] == "settings:Done"
    });
    assert_eq!(app.telegram().menu::<Settings>().await, Some(Settings::default()));
}

#[laravel::test(app = app)]
async fn taps_redraw_the_same_message(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/settings").await.assert_ok();
    app.telegram().tap(SettingsAction::Languages).await.assert_ok();

    telegram.assert_sent("editMessageText", |p| {
        p["chat_id"] == 1001
            && p["message_id"] == 1
            && p["text"] == "Pick a language"
            && p["reply_markup"]["inline_keyboard"][0][1]["callback_data"] == "settings:Pick:De"
            && p["reply_markup"]["inline_keyboard"][1][1]["url"] == "https://example.com"
    });

    app.telegram().tap(SettingsAction::Pick(Lang::De)).await.assert_ok();
    app.telegram().tap(SettingsAction::Back).await.assert_ok();

    telegram.assert_sent("editMessageText", |p| {
        p["message_id"] == 1 && p["text"] == "Language: Deutsch"
    });
    telegram.assert_sent_times("sendMessage", 1);
    telegram.assert_sent_times("answerCallbackQuery", 3);
    assert_eq!(
        app.telegram().menu::<Settings>().await,
        Some(Settings {
            lang: Lang::De,
            screen: Screen::Main,
        })
    );
    assert_eq!(
        Calls::all().await,
        ["middleware", "tap", "middleware", "tap", "middleware", "tap"]
    );
}

#[laravel::test(app = app)]
async fn only_the_owner_can_tap(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().from(1).chat(-100).text("/settings").await.assert_ok();
    app.telegram()
        .from(2)
        .chat(-100)
        .tap(SettingsAction::Languages)
        .await
        .assert_ok();

    telegram.assert_sent("answerCallbackQuery", |p| p["text"] == "This isn't your menu.");
    telegram.assert_sent_times("answerCallbackQuery", 1);
    telegram.assert_not_sent("editMessageText");
    assert!(Calls::all().await.is_empty());
    assert_eq!(
        app.telegram().chat(-100).menu::<Settings>().await,
        Some(Settings::default())
    );
}

#[laravel::test(app = app)]
async fn expired_menus_say_so(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/settings").await.assert_ok();
    app.travel(61.minutes());
    app.telegram().tap(SettingsAction::Languages).await.assert_ok();

    telegram.assert_sent("answerCallbackQuery", |p| p["text"] == "This menu has expired.");
    telegram.assert_sent_times("answerCallbackQuery", 1);
    telegram.assert_sent("editMessageReplyMarkup", |p| {
        p["chat_id"] == 1001 && p["message_id"] == 1 && empty_keyboard(p)
    });
    telegram.assert_not_sent("editMessageText");
    assert!(Calls::all().await.is_empty());
}

#[laravel::test(app = app)]
async fn taps_renew_the_menu(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().text("/settings").await.assert_ok();
    app.travel(50.minutes());
    app.telegram().tap(SettingsAction::Languages).await.assert_ok();
    app.travel(50.minutes());

    assert!(app.telegram().menu::<Settings>().await.is_some());
}

#[laravel::test(app = app)]
async fn close_removes_buttons_and_forgets(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/settings").await.assert_ok();
    app.telegram().tap(SettingsAction::Done).await.assert_ok();

    telegram.assert_sent("editMessageReplyMarkup", |p| p["message_id"] == 1 && empty_keyboard(p));
    telegram.assert_not_sent("editMessageText");
    assert!(app.telegram().menu::<Settings>().await.is_none());
}

#[laravel::test(app = app)]
async fn delete_removes_the_message(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/settings").await.assert_ok();
    app.telegram().text("/settings").await.assert_ok();
    app.telegram().tap(SettingsAction::Remove).await.assert_ok();

    telegram.assert_sent("deleteMessage", |p| p["chat_id"] == 1001 && p["message_id"] == 2);
    assert!(
        laravel::cache::get::<Value>("telegram:menu:default:1001:2")
            .await
            .unwrap()
            .is_none()
    );

    app.telegram().tap(SettingsAction::Languages).await.assert_ok();

    telegram.assert_sent("editMessageText", |p| p["message_id"] == 1);
}

#[laravel::test(app = app)]
async fn a_deleted_message_closes_the_menu(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.fail("editMessageText", 400, "Bad Request: message to edit not found");

    app.telegram().text("/settings").await.assert_ok();
    app.telegram().tap(SettingsAction::Languages).await.assert_ok();

    telegram.assert_sent_times("editMessageText", 1);
    assert!(app.telegram().menu::<Settings>().await.is_none());
}

#[laravel::test(app = app)]
async fn an_already_deleted_message_still_forgets_the_menu(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.fail("deleteMessage", 400, "Bad Request: message to delete not found");
    telegram.fail("editMessageReplyMarkup", 400, "Bad Request: message can't be edited");

    app.telegram().text("/settings").await.assert_ok();
    app.telegram().tap(SettingsAction::Remove).await.assert_ok();
    app.telegram().text("/settings").await.assert_ok();
    app.telegram().tap(SettingsAction::Done).await.assert_ok();

    telegram.assert_sent("deleteMessage", |p| p["message_id"] == 1);
    telegram.assert_sent("editMessageReplyMarkup", |p| p["message_id"] == 2);

    assert!(app.telegram().menu::<Settings>().await.is_none());
}

#[laravel::test(app = app)]
async fn a_failing_tap_changes_nothing(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/settings").await.assert_ok();
    app.telegram()
        .tap(SettingsAction::Fail)
        .allow_errors()
        .await
        .assert_ok();

    telegram.assert_not_sent("editMessageText");
    telegram.assert_sent_times("answerCallbackQuery", 1);
    assert_eq!(app.telegram().menu::<Settings>().await, Some(Settings::default()));
}

#[laravel::test(app = app)]
#[should_panic(expected = "tap failed")]
async fn a_failing_tap_is_a_handler_error(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().text("/settings").await.assert_ok();
    app.telegram().tap(SettingsAction::Fail).await;
}

#[laravel::test(app = app)]
async fn a_failing_edit_changes_nothing(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.fail("editMessageText", 400, "Bad Request: can't parse entities");

    app.telegram().text("/settings").await.assert_ok();
    let response = app.telegram().tap(SettingsAction::Languages).allow_errors().await;

    response.assert_ok();
    assert_eq!(app.telegram().menu::<Settings>().await, Some(Settings::default()));
}

#[laravel::test(app = app)]
#[should_panic(expected = "can't parse entities")]
async fn a_failing_edit_is_a_handler_error(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.fail("editMessageText", 400, "Bad Request: can't parse entities");

    app.telegram().text("/settings").await.assert_ok();
    app.telegram().tap(SettingsAction::Languages).await;
}

#[laravel::test(app = app)]
async fn stale_menu_state_is_treated_as_expired(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/settings").await.assert_ok();
    app.telegram().text("/settings").await.assert_ok();
    app.telegram().text("/settings").await.assert_ok();

    let key = |id: i32| format!("telegram:menu:default:1001:{id}");
    let ttl = std::time::Duration::from_secs(60);
    laravel::cache::put(&key(1), &json!({"name": "renamed", "owner": 1001, "state": {}}), ttl)
        .await
        .unwrap();
    laravel::cache::put(
        &key(2),
        &json!({"name": "settings", "owner": 1001, "state": {"lang": "Klingon"}}),
        ttl,
    )
    .await
    .unwrap();
    laravel::cache::put(&key(3), &json!("not a menu"), ttl).await.unwrap();

    for message_id in 1..=3 {
        let update = json!({"callback_query": {
            "id": message_id.to_string(),
            "from": {"id": 1001, "is_bot": false, "first_name": "Test"},
            "chat_instance": "1",
            "data": "settings:Languages",
            "message": {
                "message_id": message_id, "date": 1_700_000_000, "text": "Language: English",
                "chat": {"id": 1001, "type": "private", "first_name": "Test"},
            },
        }});

        app.telegram().update(update).await.assert_ok();

        assert!(
            laravel::cache::get::<Value>(&key(message_id)).await.unwrap().is_none(),
            "{message_id}"
        );
    }

    telegram.assert_sent_times("answerCallbackQuery", 3);
    telegram.assert_sent("answerCallbackQuery", |p| p["text"] == "This menu has expired.");
    telegram.assert_sent_times("editMessageReplyMarkup", 3);
    telegram.assert_not_sent("editMessageText");
}

#[laravel::test(app = app)]
async fn menus_open_in_forum_topics(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().chat(-100).topic(7).text("/settings").await.assert_ok();

    telegram.assert_sent("sendMessage", |p| p["chat_id"] == -100 && p["message_thread_id"] == 7);

    app.telegram()
        .chat(-100)
        .topic(7)
        .tap(SettingsAction::Languages)
        .await
        .assert_ok();

    telegram.assert_sent("editMessageText", |p| {
        p["chat_id"] == -100 && p["message_id"] == 1 && p["text"] == "Pick a language"
    });
    assert_eq!(
        app.telegram()
            .chat(-100)
            .menu::<Settings>()
            .await
            .map(|menu| menu.screen),
        Some(Screen::Languages)
    );
}

#[laravel::test(app = app)]
async fn taps_land_on_the_menu_in_the_builders_topic(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().chat(-100).topic(7).text("/settings").await.assert_ok();
    app.telegram().chat(-100).topic(8).text("/settings").await.assert_ok();
    app.telegram()
        .chat(-100)
        .topic(7)
        .tap(SettingsAction::Languages)
        .await
        .assert_ok();

    telegram.assert_sent("editMessageText", |p| p["message_id"] == 1);
    telegram.assert_sent_times("editMessageText", 1);
}

#[laravel::test(app = app)]
async fn menu_taps_win_over_catch_all_routes(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/settings").await.assert_ok();
    app.telegram().tap(SettingsAction::Languages).await.assert_ok();
    app.telegram().callback("other").await.assert_ok();

    telegram.assert_sent("editMessageText", |p| p["text"] == "Pick a language");
    assert_eq!(Calls::all().await, ["middleware", "tap", "catch-all"]);
}

#[laravel::test(app = duplicate_app)]
#[should_panic(
    expected = "The callback data prefix `settings` is used by both bot.callback_data::<menus::Other>(..) and bot.menu::<menus::Settings>() on this bot"
)]
async fn duplicate_menu_prefixes_panic(_app: Application) {}

#[laravel::test(app = app)]
#[should_panic(
    expected = "The `unregistered` menu isn't registered on the `default` Telegram bot. Add `bot.menu::<menus::Unregistered>()` to the bot's routes."
)]
async fn open_unregistered_menu_explains(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().text("/unregistered").await;
}

#[derive(Default, Serialize, Deserialize)]
struct Copycat;

impl Menu for Copycat {
    const NAME: &'static str = "settings";

    type Action = Nothing;

    fn render(&self) -> View<Nothing> {
        View::new("Copy")
    }

    async fn tap(&mut self, _: Context, _: Nothing) -> laravel::Result<MenuFlow> {
        Ok(MenuFlow::Stay)
    }
}

fn same_name(bot: &mut Bot) {
    bot.menu::<Settings>();
    bot.menu::<Copycat>();
}

fn same_name_app() -> Application {
    configure(TelegramServiceProvider::routes(same_name)).create()
}

#[laravel::test(app = same_name_app)]
#[should_panic(expected = "Two menus are named `settings`. Give each menu its own `NAME`.")]
async fn duplicate_menu_names_panic(_app: Application) {}

#[laravel::test(app = app)]
async fn undecodable_menu_data_expires(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/settings").await.assert_ok();
    app.telegram().callback("settings:Gone").await.assert_ok();

    telegram.assert_sent("answerCallbackQuery", |p| p["text"] == "This menu has expired.");
    telegram.assert_sent_times("answerCallbackQuery", 1);
    telegram.assert_sent("editMessageReplyMarkup", |p| p["message_id"] == 1 && empty_keyboard(p));
    assert!(Calls::all().await.is_empty());
    assert!(app.telegram().menu::<Settings>().await.is_none());
}

#[laravel::test(app = app)]
async fn a_strangers_undecodable_tap_changes_nothing(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().from(1).chat(-100).text("/settings").await.assert_ok();
    app.telegram()
        .from(2)
        .chat(-100)
        .callback("settings:Gone")
        .await
        .assert_ok();

    telegram.assert_sent("answerCallbackQuery", |p| p["text"] == "This isn't your menu.");
    telegram.assert_sent_times("answerCallbackQuery", 1);
    telegram.assert_not_sent("editMessageReplyMarkup");
    assert_eq!(
        app.telegram().chat(-100).menu::<Settings>().await,
        Some(Settings::default())
    );
}

#[laravel::test(app = app)]
#[should_panic(
    expected = "The `settings` menu isn't registered on the `default` Telegram bot. Add `bot.menu::<menus::Copycat>()` to the bot's routes."
)]
async fn open_a_menu_sharing_a_registered_name_explains(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().text("/copycat").await;
}

#[laravel::test(app = app)]
async fn a_failing_button_removal_still_forgets_the_menu(app: Application) {
    let telegram = app.swap(Telegram::fake());
    telegram.fail("editMessageReplyMarkup", 500, "Internal Server Error");

    app.telegram().text("/settings").await.assert_ok();
    app.telegram()
        .callback("settings:Gone")
        .allow_errors()
        .await
        .assert_ok();

    assert!(app.telegram().menu::<Settings>().await.is_none());
}

#[laravel::test(app = app)]
async fn double_taps_run_one_after_the_other(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/tally").await.assert_ok();
    let (first, second) = tokio::join!(app.telegram().tap(Add), app.telegram().tap(Add));
    first.assert_ok();
    second.assert_ok();

    let edits: Vec<_> = telegram
        .sent("editMessageText")
        .iter()
        .map(|call| call.params["text"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(edits, ["Count: 1", "Count: 2"]);
    assert_eq!(app.telegram().menu::<Tally>().await, Some(Tally { count: 2 }));
}

#[laravel::test(app = app)]
async fn a_held_menu_lock_answers_503(app: Application) {
    tokio::time::pause();
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/settings").await.assert_ok();
    let lock = cache::lock("telegram:menu:default:1001:1:lock", Duration::from_secs(30)).unwrap();
    assert!(lock.acquire().await.unwrap());

    let response = app.telegram().tap(SettingsAction::Languages).allow_errors().await;

    response.assert_status(503);
    response.assert_header("x-telegram-laravel-error", "1");
    telegram.assert_not_sent("editMessageText");
    telegram.assert_not_sent("answerCallbackQuery");
    assert!(Calls::all().await.is_empty());
}

#[laravel::test(app = conversing)]
async fn a_held_conversation_lock_answers_503_for_menus(app: Application) {
    tokio::time::pause();
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/settings").await.assert_ok();
    let key = ConversationKey::new("default", 1001, 0, 1001);
    let lock = cache::lock(&key.lock_name(), Duration::from_secs(30)).unwrap();
    assert!(lock.acquire().await.unwrap());

    let response = app.telegram().tap(SettingsAction::Languages).allow_errors().await;

    response.assert_status(503);
    telegram.assert_not_sent("editMessageText");
    telegram.assert_not_sent("answerCallbackQuery");
}

#[laravel::test(app = locks_down)]
async fn a_cache_outage_while_locking_a_menu_answers_503(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/settings").await.assert_ok();
    let response = app.telegram().tap(SettingsAction::Languages).allow_errors().await;

    response.assert_status(503);
    response.assert_header("x-telegram-laravel-error", "1");
    telegram.assert_not_sent("answerCallbackQuery");
}

#[laravel::test(app = reads_down)]
async fn a_cache_outage_while_loading_a_menu_answers_503(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/settings").await.assert_ok();
    let response = app.telegram().tap(SettingsAction::Languages).allow_errors().await;

    response.assert_status(503);
    response.assert_header("x-telegram-laravel-error", "1");
    telegram.assert_not_sent("answerCallbackQuery");
    telegram.assert_not_sent("editMessageText");
}

#[laravel::test(app = conversing)]
async fn menu_taps_leave_conversations_alone(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/settings").await.assert_ok();
    app.telegram().text("/signup").await.assert_ok();
    app.telegram().tap(SettingsAction::Languages).await.assert_ok();

    telegram.assert_sent("editMessageText", |p| {
        p["message_id"] == 1 && p["text"] == "Pick a language"
    });
    assert_eq!(app.telegram().conversation::<Signup>().await, Some(Signup::default()));
    assert_eq!(conversation_calls(Calls::all().await), ["tap"]);
}

#[laravel::test(app = conversing)]
async fn a_tap_can_start_a_conversation(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/settings").await.assert_ok();
    app.telegram().text("/signup").await.assert_ok();
    app.telegram().tap(SettingsAction::Rename).await.assert_ok();

    telegram.assert_sent("sendMessage", |p| p["text"] == "What should it be called?");
    telegram.assert_sent("editMessageText", |p| p["message_id"] == 1);
    assert_eq!(app.telegram().conversation::<Rename>().await, Some(Rename::default()));
    assert_eq!(
        conversation_calls(Calls::all().await),
        ["tap", "rename started", "signup ended: Replaced"]
    );
}

#[laravel::test(app = conversing)]
async fn a_tap_can_end_the_conversation(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().text("/settings").await.assert_ok();
    app.telegram().text("/signup").await.assert_ok();
    app.telegram().tap(SettingsAction::Cancel).await.assert_ok();

    assert!(app.telegram().conversation::<Signup>().await.is_none());
    assert_eq!(
        conversation_calls(Calls::all().await),
        ["tap", "signup ended: Cancelled"]
    );
}

#[laravel::test(app = conversing)]
async fn a_failing_tap_discards_its_conversation_intents(app: Application) {
    app.swap(Telegram::fake());

    app.telegram().text("/settings").await.assert_ok();
    app.telegram().text("/signup").await.assert_ok();
    app.telegram()
        .tap(SettingsAction::RenameThenFail)
        .allow_errors()
        .await
        .assert_ok();

    assert_eq!(app.telegram().conversation::<Signup>().await, Some(Signup::default()));
    assert_eq!(conversation_calls(Calls::all().await), ["tap", "rename started"]);
}

#[laravel::test(app = app)]
async fn menus_work_on_bots_without_conversations(app: Application) {
    tokio::time::pause();
    let telegram = app.swap(Telegram::fake());
    let key = ConversationKey::new("default", 1001, 0, 1001);
    let lock = cache::lock(&key.lock_name(), Duration::from_secs(30)).unwrap();
    assert!(lock.acquire().await.unwrap());

    app.telegram().text("/settings").await.assert_ok();
    app.telegram().tap(SettingsAction::Languages).await.assert_ok();

    telegram.assert_sent("editMessageText", |p| p["text"] == "Pick a language");
}

#[laravel::test(app = app)]
async fn a_tap_can_answer_its_own_callback(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/settings").await.assert_ok();
    app.telegram().tap(SettingsAction::Toast).await.assert_ok();

    telegram.assert_sent("answerCallbackQuery", |p| p["text"] == "Saved");
    telegram.assert_sent_times("answerCallbackQuery", 1);
}

#[laravel::test(app = guarded)]
async fn a_tap_blocked_by_middleware_changes_nothing(app: Application) {
    let telegram = app.swap(Telegram::fake());

    app.telegram().text("/tally").await.assert_ok();
    app.telegram().tap(Add).await.assert_ok();

    telegram.assert_sent_times("answerCallbackQuery", 1);
    telegram.assert_sent("answerCallbackQuery", |p| p.get("text").is_none());
    telegram.assert_not_sent("editMessageText");
    telegram.assert_not_sent("editMessageReplyMarkup");
    assert_eq!(app.telegram().menu::<Tally>().await, Some(Tally::default()));
}

#[test]
fn render_can_be_checked_directly() {
    let view = Settings {
        lang: Lang::De,
        screen: Screen::Languages,
    }
    .render();

    assert_eq!(view.text(), "Pick a language");
    assert_eq!(
        view.rows().unwrap(),
        [
            vec![("English", "settings:Pick:En"), ("Deutsch", "settings:Pick:De")],
            vec![("Back", "settings:Back"), ("Help", "https://example.com")],
        ]
    );
}
