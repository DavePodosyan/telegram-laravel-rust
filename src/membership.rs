use frankenstein::types::{ChatMember, ChatMemberUpdated, ChatType};
use frankenstein::updates::UpdateContent;

use crate::Context;
use crate::pipeline::Outcome;
use crate::router::Bot;
use crate::webhook::run_guarded;

/// A change to the bot's own place in a chat, from a `my_chat_member` update.
///
/// Route it with [`Bot::membership`](crate::Bot::membership).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Membership {
    /// The person blocked the bot in their private chat.
    Blocked,
    /// The person unblocked the bot in their private chat.
    Unblocked,
    /// The bot joined a group, supergroup or channel.
    Added,
    /// The bot left, or was removed from, a group, supergroup or channel.
    Removed,
    /// Anything else, such as the bot's rights changing in a group.
    Changed,
}

/// What the `my_chat_member` update means for the bot.
pub(crate) fn from_update(update: &ChatMemberUpdated) -> Membership {
    let (old, new) = (&update.old_chat_member, &update.new_chat_member);
    let gone = |member: &ChatMember| matches!(member, ChatMember::Left(_) | ChatMember::Kicked(_));
    let present = |member: &ChatMember| {
        matches!(
            member,
            ChatMember::Member(_) | ChatMember::Administrator(_) | ChatMember::Restricted(_)
        )
    };

    if update.chat.type_field == ChatType::Private {
        return match (old, new) {
            (_, ChatMember::Kicked(_)) => Membership::Blocked,
            (ChatMember::Kicked(_), ChatMember::Member(_)) => Membership::Unblocked,
            _ => Membership::Changed,
        };
    }

    if gone(old) && present(new) {
        Membership::Added
    } else if gone(new) {
        Membership::Removed
    } else {
        Membership::Changed
    }
}

/// The update's [`Membership`], when it is a `my_chat_member` update.
pub(crate) fn of(ctx: &Context) -> Option<Membership> {
    match &ctx.update().content {
        UpdateContent::MyChatMember(update) => Some(from_update(update)),
        _ => None,
    }
}

/// Runs the bot's membership route for a `my_chat_member` update, or returns `None` for any other
/// update or a bot without membership routes. An update no route matches is ignored.
pub(crate) async fn handle(bot: &Bot, ctx: &Context) -> Option<Outcome> {
    if !bot.has_membership_routes() || of(ctx).is_none() {
        return None;
    }

    let Some(matched) = bot.find_membership(ctx) else {
        tracing::debug!(
            bot = ctx.bot_name(),
            "A Telegram membership change reached no membership route"
        );

        return Some(Outcome::Handled);
    };

    Some(Outcome::from_result(
        run_guarded(&matched.middleware, matched.handler, ctx.clone()).await,
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn change(chat: &str, old: &str, new: &str) -> Membership {
        let bot = json!({"id": 999, "is_bot": true, "first_name": "Bot"});
        let status = |status: &str| match status {
            "kicked" => json!({"status": "kicked", "user": bot, "until_date": 0}),
            "restricted" => json!({
                "status": "restricted", "user": bot, "is_member": true, "until_date": 0,
                "can_send_messages": false, "can_send_audios": false, "can_send_documents": false,
                "can_send_photos": false, "can_send_videos": false, "can_send_video_notes": false,
                "can_send_voice_notes": false, "can_send_polls": false, "can_send_other_messages": false,
                "can_add_web_page_previews": false, "can_react_to_messages": false, "can_change_info": false,
                "can_invite_users": false, "can_pin_messages": false, "can_manage_topics": false,
                "can_edit_tag": false,
            }),
            "administrator" => json!({
                "status": "administrator", "user": bot, "can_be_edited": false, "is_anonymous": false,
                "can_manage_chat": true, "can_delete_messages": true, "can_manage_video_chats": true,
                "can_restrict_members": true, "can_promote_members": false, "can_change_info": true,
                "can_invite_users": true, "can_post_stories": false, "can_edit_stories": false,
                "can_delete_stories": false, "can_manage_direct_messages": false, "can_send_welcome_messages": false,
            }),
            status => json!({"status": status, "user": bot}),
        };
        let update = json!({
            "chat": {"id": if chat == "private" { 1001 } else { -100 }, "type": chat, "title": "Chat", "first_name": "Test"},
            "from": {"id": 1001, "is_bot": false, "first_name": "Test"},
            "date": 1_700_000_000,
            "old_chat_member": status(old),
            "new_chat_member": status(new),
        });

        from_update(&serde_json::from_value(update).expect("the update should deserialize"))
    }

    #[test]
    fn status_mapping() {
        use Membership::*;

        let rows = [
            ("private", "member", "kicked", Blocked),
            ("private", "left", "kicked", Blocked),
            ("private", "kicked", "member", Unblocked),
            ("private", "member", "left", Changed),
            ("private", "kicked", "left", Changed),
            ("group", "left", "member", Added),
            ("group", "kicked", "member", Added),
            ("supergroup", "left", "administrator", Added),
            ("supergroup", "kicked", "restricted", Added),
            ("channel", "left", "administrator", Added),
            ("group", "member", "left", Removed),
            ("supergroup", "administrator", "kicked", Removed),
            ("channel", "administrator", "left", Removed),
            ("group", "member", "administrator", Changed),
            ("supergroup", "administrator", "member", Changed),
            ("supergroup", "member", "restricted", Changed),
        ];

        for (chat, old, new, expected) in rows {
            assert_eq!(change(chat, old, new), expected, "{chat}: {old} -> {new}");
        }
    }
}
