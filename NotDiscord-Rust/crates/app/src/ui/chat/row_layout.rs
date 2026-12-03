//! Exact row measurements for text-only history. Rich and changing rows still
//! use their ordinary renderer so media, async state and spoilers keep control
//! of their own geometry.
use super::*;

const OVERSCAN: f32 = 160.;
const KEY: &str = "chat-row-measurements";

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Layout {
    pub width: f32,
    pub zoom: f32,
    pub chat_size: f32,
    pub item_spacing: Vec2,
    pub compact: bool,
    pub discord: bool,
    pub compact_messages: bool,
    pub message_spacing: Option<u8>,
    pub color_name_emojis: bool,
    pub show_server_tags: bool,
    pub lightweight: bool,
    pub fonts: egui::Id,
}

#[derive(Clone, Copy)]
struct Measurement {
    size: Vec2,
    pass: u64,
}

#[derive(Clone, Default)]
pub(super) struct RowCache {
    layout: Option<Layout>,
    owner: Option<egui::Id>,
    rows: HashMap<egui::Id, Measurement>,
}

impl RowCache {
    pub(super) fn take(ctx: &egui::Context) -> Self {
        ctx.data_mut(|data| data.remove_temp(egui::Id::new(KEY))).unwrap_or_default()
    }

    pub(super) fn update(&mut self, owner: egui::Id, layout: Layout) {
        if self.owner != Some(owner) || self.layout != Some(layout) {
            self.rows.clear();
            self.owner = Some(owner);
            self.layout = Some(layout);
        }
    }

    pub(super) fn reused_size(&mut self, key: egui::Id, pass: u64, top: f32,
        viewport: egui::Rect, keep_labels: bool) -> Option<Vec2> {
        let measurement = self.rows.get_mut(&key)?;
        let outside = top > viewport.bottom() + OVERSCAN
            || top + measurement.size.y < viewport.top() - OVERSCAN;
        if outside && !keep_labels {
            measurement.pass = pass;
            Some(measurement.size)
        } else { None }
    }

    pub(super) fn measure(&mut self, key: egui::Id, pass: u64, size: Vec2) {
        self.rows.insert(key, Measurement { size, pass });
    }

    pub(super) fn store(mut self, ctx: &egui::Context, pass: u64) {
        self.rows.retain(|_, measurement| measurement.pass == pass);
        ctx.data_mut(|data| data.insert_temp(egui::Id::new(KEY), self));
    }
}

pub(super) fn owner(scope: egui::Id, state: &AppSnapshot) -> egui::Id {
    scope.with((state.notification_generation, &state.selected_guild_id, state.signed_in,
        state.current_user.as_ref().map(|person| person.id.as_str())))
}

pub(super) fn font_identity(ui: &egui::Ui) -> egui::Id {
    ui.fonts(|fonts| {
        let definitions = fonts.definitions();
        let families = egui::Id::new(&definitions.families);
        definitions.font_data.iter().fold(families, |id, (name, data)| {
            id.with((name, std::sync::Arc::as_ptr(data) as usize))
        })
    })
}

pub(super) fn signature(message: &ChatMessage, state: &AppSnapshot, continuation: bool,
    day: Option<chrono::NaiveDate>, tag: Option<&ServerTag>, width: f32) -> Option<egui::Id> {
    if message.id.is_empty() || message.message_type != 0 || message.deleted || message.edited
        || message.forwarded || !message.webhook_id.is_empty() || message.reply_preview.is_some()
        || message.reply_to.is_some() || !message.previous_contents.is_empty() || message.components_v2
        || !message.embeds.is_empty() || !message.components.is_empty() || !message.attachments.is_empty()
        || !message.stickers.is_empty() || !message.reactions.is_empty() || !message.mentions.is_empty()
        || !message.mention_games.is_empty() || message.mentions_everyone
        // Rich links, inline emoji, time-dependent atoms and interactive spoilers
        // can appear in the text even when there are no structured attachments.
        || message.content.contains([':', '<', '|', '@'])
        || message.content.chars().any(|ch| ch >= '\u{300}' || ch == '\u{ad}')
    {
        return None;
    }
    let author = (!continuation).then(|| message_display_name(message, state));
    let tag = tag.map(|tag| (tag.text.as_str(), tag.badge.is_some()));
    Some(egui::Id::new((&message.channel_id, &message.id, &message.content, message.timestamp,
        author, day, continuation, tag, message.author.is_bot, width.to_bits())))
}
