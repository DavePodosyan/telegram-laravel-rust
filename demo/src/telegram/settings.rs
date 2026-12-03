use serde::{Deserialize, Serialize};
use telegram_laravel::prelude::*;

/// A menu that edits itself in place: a language screen and a notifications toggle.
#[derive(Default, Serialize, Deserialize)]
pub struct Settings {
    pub lang: Lang,
    pub notifications: bool,
    screen: Screen,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lang {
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

#[derive(Default, Serialize, Deserialize)]
enum Screen {
    #[default]
    Main,
    Languages,
}

/// What the menu's buttons do.
#[derive(Serialize, Deserialize)]
pub enum SettingsAction {
    Languages,
    Pick(Lang),
    ToggleNotifications,
    Back,
    Done,
}

impl CallbackData for SettingsAction {
    const PREFIX: &'static str = "settings";
}

impl Menu for Settings {
    const NAME: &'static str = "settings";

    type Action = SettingsAction;

    fn render(&self) -> View<SettingsAction> {
        let (status, toggle) = if self.notifications {
            ("on", "Turn notifications off")
        } else {
            ("off", "Turn notifications on")
        };
        let pick = |lang: Lang| {
            let mark = if lang == self.lang { "✓ " } else { "" };
            action(format!("{mark}{}", lang.name()), SettingsAction::Pick(lang))
        };

        match self.screen {
            Screen::Main => View::new(format!("Language: {}\nNotifications: {status}", self.lang.name()))
                .row([action("Change language", SettingsAction::Languages)])
                .row([action(toggle, SettingsAction::ToggleNotifications)])
                .row([action("Done", SettingsAction::Done)]),
            Screen::Languages => View::new("Pick a language")
                .row([pick(Lang::En), pick(Lang::De)])
                .row([action("Back", SettingsAction::Back)]),
        }
    }

    async fn tap(&mut self, _: Context, action: SettingsAction) -> laravel::Result<MenuFlow> {
        match action {
            SettingsAction::Languages => self.screen = Screen::Languages,
            SettingsAction::Pick(lang) => {
                self.lang = lang;
                self.screen = Screen::Main;
            }
            SettingsAction::ToggleNotifications => self.notifications = !self.notifications,
            SettingsAction::Back => self.screen = Screen::Main,
            SettingsAction::Done => return Ok(MenuFlow::Close),
        }

        Ok(MenuFlow::Stay)
    }
}
