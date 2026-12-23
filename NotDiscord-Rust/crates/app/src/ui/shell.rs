use super::*;
use eframe::egui::{self, Align, Layout, Vec2};
use notdiscord_core::models::VoiceRejoinState;
use std::sync::Arc;

pub(super) mod row_index;
use row_index::{MemberIndex, MemberSpan};

#[derive(Clone)]
struct FriendsFilter {
    online_only: bool,
    query: String,
}
impl Default for FriendsFilter {
    fn default() -> Self { Self { online_only: true, query: String::new() } }
}
fn friends_visible<'a>(state: &'a AppSnapshot, filter: &FriendsFilter) -> Vec<&'a Relationship> {
    let query = filter.query.trim().trim_start_matches('@').to_lowercase();
    state
        .relationships
        .iter()
        .filter(|relation| {
            let category = if state.view == "requests" {
                matches!(relation.kind, 3 | 4)
            } else {
                relation.kind == 1
            };
            let connected = state.view == "requests" || !filter.online_only
                || state
                    .user_presences
                    .get(&relation.user.id)
                    .is_some_and(|presence| {
                        matches!(presence.status.as_str(), "online" | "idle" | "dnd")
                    });
            let person = &relation.user;
            category
                && (state.view == "requests" || connected)
                && (query.is_empty()
                    || [
                        person.name.as_str(),
                        person.display_name.as_str(),
                        person.username.as_str(),
                    ]
                    .iter()
                    .any(|name| name.to_lowercase().contains(&query)))
        })
        .collect()
}

fn has_status(text: &str, emoji: Option<&StatusEmoji>) -> bool {
    !text.trim().is_empty() || emoji.is_some()
}
fn mic_test_blocks_calls(ctx: &egui::Context) -> bool {
    ctx.data(|data|data.get_temp::<Value>(egui::Id::new("mic-test-state")))
        .is_some_and(|state|state["active"]==true || state["pending"]==true)
}
fn nav_secondary(item: &NavItem) -> bool {
    has_status(&item.custom_status, item.custom_status_emoji.as_ref())
        || !item.activity_text.is_empty()
        || !item.subtitle.is_empty()
        || item.activities.iter().any(|activity| activity.kind != 4)
        || !item.presence.is_empty()
}
fn nav_metrics(item: &NavItem, compact: bool, spacious: bool, desktop: bool) -> (u8, f32) {
    let spacing = if spacious { 10. } else { 0. };
    let density = u8::from(compact) * 8 | u8::from(spacious) * 16 | u8::from(desktop) * 32;
    if matches!(item.kind.as_str(), "category" | "section") {
        let height = if desktop { 28. } else { 30. };
        return (128 | density, height + spacing * 0.5);
    }
    let private = matches!(item.kind.as_str(), "dm" | "group");
    let secondary = nav_secondary(item);
    let flags = density | u8::from(secondary) | u8::from(item.has_active_call) * 2 | u8::from(private) * 4;
    let height = if desktop {
        if private {
            match (item.has_active_call, secondary) {
                (true, true) => if compact { 56. } else { 60. },
                (true, false) | (false, true) => if compact { 40. } else { 46. },
                (false, false) => if compact { 34. } else { 40. },
            }
        } else if compact {
            28.
        } else {
            34.
        }
    } else if private {
        if item.has_active_call && secondary {
            if compact { 60. } else { 68. }
        } else {
            if compact { 48. } else { 56. }
        }
    } else if compact {
        34.
    } else {
        38.
    };
    (flags, height + spacing)
}

const WIDE_SHELL: f32 = 1200.;
const NARROW_SHELL: f32 = 840.;
const RAIL_WIDTH: f32 = 72.;
const NAV_WIDTH: f32 = 272.;
const PROFILE_WIDTH: f32 = 248.;
const ACCOUNT_HEIGHT: f32 = 72.;
const ACCOUNT_MARGIN: i8 = 16;
const CALL_STRIP_HEIGHT: f32 = 104.;
const HEADER_HEIGHT: f32 = 56.;

#[derive(Clone, Copy)]
struct ShellLayout {
    narrow_at: f32,
    members_at: f32,
    rail: f32,
    navigation: f32,
    members: f32,
    account: f32,
    account_margin: i8,
    account_inset: f32,
    call: f32,
    chrome: f32,
    header: f32,
}

impl ShellLayout {
    fn new(desktop: bool) -> Self {
        if desktop {
            Self {
                narrow_at: 760.,
                members_at: 1096.,
                rail: 64.,
                navigation: 240.,
                members: 224.,
                account: 56.,
                account_margin: 10,
                account_inset: 6.,
                call: 92.,
                chrome: 40.,
                header: 48.,
            }
        } else {
            Self {
                narrow_at: NARROW_SHELL,
                members_at: WIDE_SHELL,
                rail: RAIL_WIDTH,
                navigation: NAV_WIDTH,
                members: PROFILE_WIDTH,
                account: ACCOUNT_HEIGHT,
                account_margin: ACCOUNT_MARGIN,
                account_inset: 0.,
                call: CALL_STRIP_HEIGHT,
                chrome: 32.,
                header: HEADER_HEIGHT,
            }
        }
    }

    fn inline_members(self, ctx: &egui::Context) -> bool {
        let width = ctx.content_rect().width();
        width >= self.members_at
            && width - self.rail - self.navigation - self.members >= chat::minimum_chat_pane_width(ctx)
    }
}
pub(super) fn fitted_text(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    text: &str,
    size: f32,
    color: Color32,
) -> egui::Response {
    fitted_text_width(ui, rect, text, egui::FontId::proportional(size), color).0
}

fn fitted_text_width(
    ui: &mut egui::Ui,
    rect: egui::Rect,
    text: &str,
    font: egui::FontId,
    color: Color32,
) -> (egui::Response, f32) {
    let mut job = egui::text::LayoutJob::simple(
        text.split_whitespace().collect::<Vec<_>>().join(" "),
        font,
        color,
        rect.width().max(0.),
    );
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let width = galley.size().x.min(rect.width());
    let position = rect.left_center() - egui::vec2(0., galley.size().y / 2.);
    ui.painter()
        .with_clip_rect(rect)
        .galley(position, galley, color);
    let response = ui
        .interact(
            rect,
            ui.id()
                .with(("fit-text", rect.left().to_bits(), rect.top().to_bits())),
            egui::Sense::hover(),
        )
        .on_hover_text(text);
    (response, width)
}

enum IdentityPart<'a> {
    Text(std::sync::Arc<egui::Galley>),
    Emoji(&'a str),
}

fn identity_parts<'a>(
    ui: &egui::Ui,
    text: &'a str,
    font: egui::FontId,
    color: Color32,
    width: f32,
) -> (Vec<IdentityPart<'a>>, f32) {
    use unicode_segmentation::UnicodeSegmentation;
    let mut parts = Vec::new();
    let mut used = 0.;
    let mut start = 0;
    let append_text = |parts: &mut Vec<IdentityPart<'a>>, text: &str, width: f32| {
        if text.is_empty() || width <= 0. {
            return 0.;
        }
        let mut job = egui::text::LayoutJob::simple(text.to_owned(), font.clone(), color, width);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
        let advance = galley.size().x;
        parts.push(IdentityPart::Text(galley));
        advance
    };
    for (index, element) in text
        .grapheme_indices(true)
        .filter(|(_, element)| super::is_color_emoji(element))
        .take(12)
    {
        used += append_text(&mut parts, &text[start..index], width - used);
        if used + font.size > width {
            return (parts, used);
        }
        parts.push(IdentityPart::Emoji(element));
        used += font.size;
        start = index + element.len();
    }
    used += append_text(&mut parts, &text[start..], width - used);
    (parts, used)
}

pub(super) fn contains_color_emoji(text: &str) -> bool {
    use unicode_segmentation::UnicodeSegmentation;
    !text.is_ascii() && text.graphemes(true).any(super::is_color_emoji)
}

fn paint_activity(ui: &egui::Ui, rect: egui::Rect, music: bool) {
    let color = Color32::from_rgb(35, 165, 90);
    let stroke = egui::Stroke::new(1.6_f32, color);
    let point = |x: f32, y: f32| {
        egui::pos2(
            rect.left() + rect.width() * x / 24.,
            rect.top() + rect.height() * y / 24.,
        )
    };
    if music {
        ui.painter()
            .line_segment([point(8., 19.), point(8., 5.)], stroke);
        ui.painter()
            .line_segment([point(8., 5.), point(20., 2.)], stroke);
        ui.painter()
            .line_segment([point(20., 2.), point(20., 16.)], stroke);
        ui.painter().add(egui::Shape::ellipse_filled(
            point(5., 19.),
            egui::vec2(rect.width() * 0.16, rect.height() * 0.11),
            color,
        ));
        ui.painter().add(egui::Shape::ellipse_filled(
            point(17., 16.),
            egui::vec2(rect.width() * 0.16, rect.height() * 0.11),
            color,
        ));
    } else {
        ui.painter().add(egui::Shape::closed_line(
            vec![
                point(5., 5.),
                point(19., 5.),
                point(23., 19.),
                point(20., 22.),
                point(14., 17.),
                point(10., 17.),
                point(4., 22.),
                point(1., 19.),
            ],
            stroke,
        ));
        ui.painter()
            .line_segment([point(7., 8.), point(7., 14.)], stroke);
        ui.painter()
            .line_segment([point(4., 11.), point(10., 11.)], stroke);
        ui.painter().circle_filled(point(16., 10.), 1.1, color);
        ui.painter().circle_filled(point(19., 13.), 1.1, color);
    }
}
enum NavigationRow<'a> {
    Section(&'static str),
    Item(&'a NavItem),
}
fn category_key(state: &AppSnapshot) -> egui::Id {
    egui::Id::new(("collapsed-channel-categories", state.current_user.as_ref().map(|user| user.id.as_str()).unwrap_or(""), &state.selected_guild_id))
}
fn collapsed_categories(ctx: &egui::Context, state: &AppSnapshot) -> Option<Arc<HashSet<String>>> {
    ctx.data(|data| data.get_temp(category_key(state)))
}
#[cfg(test)]
fn hidden_by_category(ctx: &egui::Context, state: &AppSnapshot, item: &NavItem) -> bool {
    let Some(collapsed) = collapsed_categories(ctx, state) else { return false; };
    let mut parent = item.parent_id.as_str();
    for _ in 0..16 {
        if collapsed.contains(parent) { return true; }
        let Some(item) = state.channels.iter().find(|item| item.id == parent) else { break; };
        parent = item.parent_id.as_str();
    }
    false
}
fn own_game(state: &AppSnapshot) -> Option<&str> {
    (state.signed_in && state.game_activity_running && state.game_activity_configured && state.game_activity_enabled
        && matches!(state.self_presence.as_str(), "online" | "idle" | "dnd") && !state.custom_activity_label.trim().is_empty())
        .then_some(state.custom_activity_label.as_str())
}
/// A shared voice session is independent of the base presence and of DM
/// ringing. Reserve only part of the name line, keeping row geometry stable.
fn friend_voice_badge(
    ui: &mut egui::Ui, rect: egui::Rect, state: &AppSnapshot, user: &str,
) -> egui::Rect {
    if rect.width() < 48. || !state.friends_in_voice.contains(user) { return rect; }
    let label = rect.width() >= 134.;
    let badge = rect.with_min_x(rect.right() - if label { 62. } else { 21. });
    let color = presence_color("online");
    ui.painter().rect_filled(badge.shrink2(egui::vec2(0., 1.)), 8., color.gamma_multiply(0.18));
    let center = badge.left_center() + egui::vec2(10.5, 0.);
    super::icons::paint_call(ui.painter(), egui::Rect::from_center_size(center, Vec2::splat(13.)), color);
    if label {
        fitted_text(ui, badge.with_min_x(badge.left() + 21.), "En voz", 12., color);
    }
    ui.interact(badge, ui.id().with(("friend-voice", user)), egui::Sense::hover())
        .on_hover_text("En llamada en un servidor en común");
    rect.with_max_x(badge.left() - 4.)
}
pub(super) fn member_game(state:&AppSnapshot,id:&str,presence:&str,activities:&[PresenceActivity])->String {
    if matches!(presence,"offline"|"invisible") {return String::new();}
    let is_self=state.current_user.as_ref().is_some_and(|user|user.id==id);
    if is_self&&state.game_activity_configured {
        return own_game(state).map(|game|format!("Jugando a {game}")).unwrap_or_default();
    }
    activities.iter().find(|activity|matches!(activity.kind,0|5))
        .map(|activity|notdiscord_core::parsing::presence_summary(std::slice::from_ref(activity))).unwrap_or_default()
}
pub(super) fn guild_voice_game(state:&AppSnapshot,member:&notdiscord_core::guild_settings::GuildVoiceMember)->String {
    let cached=state.guild_members.iter().find(|person|person.user.id==member.user.id);
    let live=state.user_presences.get(&member.user.id);
    let presence=live.map(|presence|presence.status.as_str()).or_else(||cached.map(|member|member.presence.as_str())).unwrap_or("");
    let activities=live.map(|presence|presence.activities.as_slice()).or_else(||cached.map(|member|member.activities.as_slice())).unwrap_or(&[]);
    member_game(state,&member.user.id,presence,activities)
}
pub(super) fn guild_voice_member_height(state:&AppSnapshot,member:&notdiscord_core::guild_settings::GuildVoiceMember)->f32 {
    if guild_voice_game(state,member).is_empty(){32.}else{48.}
}
pub(super) fn draw_member_voice_flags(ui:&mut egui::Ui,rect:egui::Rect,state:&AppSnapshot,
    guild:&str,user:&str,channel:Option<&str>)->f32 {
    let snapshot=state.guild_voice_members.iter().find(|member|member.guild_id==guild&&member.user.id==user
        && channel.is_none_or(|channel|member.channel_id==channel)
        && state.channels.iter().any(|item|item.id==member.channel_id));
    let active=!guild.is_empty()&&state.call_guild_id==guild&&(state.voice_connected||state.voice_connecting)
        &&channel.is_none_or(|channel|state.call_channel_id==channel);
    let participant=active.then(||state.call_participants.iter().find(|person|person.user.id==user)).flatten();
    let (muted,deafened,camera,screen)=if let Some(person)=participant {
        (person.self_mute||person.server_mute,person.self_deaf||person.server_deaf,
            person.self_video||person.is_self&&state.camera_enabled,
            person.screen_sharing||person.is_self&&state.screen_sharing)
    } else if let Some(member)=snapshot {
        (member.muted||member.self_mute||member.server_mute,member.deafened||member.self_deaf||member.server_deaf,
            member.self_video,member.screen_sharing)
    } else {(false,false,false,false)};
    let mut right=rect.right()-4.;
    for (visible,icon,slash,label) in [(screen,Icon::Screen,false,"Compartiendo pantalla"),
        (camera,Icon::Video,false,"Cámara activa"),(deafened,Icon::Headphones,true,"Ensordecido"),
        (muted,Icon::Mic,true,"Micrófono silenciado")] {
        if visible {
            let flag=egui::Rect::from_min_size(egui::pos2(right-18.,rect.top()+5.),egui::vec2(18.,18.));
            ui.scope_builder(egui::UiBuilder::new().max_rect(flag),|ui|icon_button(ui,icon,18.,true,slash).on_hover_text(label));
            right-=20.;
        }
    }
    right
}
fn connection_notice_visible(state: &AppSnapshot) -> bool {
    // A chosen presence or an isolated failed request never reaches this phase,
    // and a terminal safety stop keeps its own banner and action.
    state.signed_in && state.connection_phase.lost()
        && state.network_safety == notdiscord_core::safety::SafetyState::Allowed
}
fn connection_notice_height(state: &AppSnapshot, compact: bool) -> f32 {
    if !connection_notice_visible(state) { 0. } else if compact { 46. } else { 70. }
}
fn left_footer_height(state: &AppSnapshot, compact: bool, update_visible: bool, layout: ShellLayout) -> f32 {
    (if state.signed_in { layout.account } else { layout.account + 40. })
        + connection_notice_height(state, compact)
        + if update_visible { 48. } else { 0. }
        + if own_game(state).is_some() { if compact { 42. } else { 64. } } else { 0. }
        + if state.voice_rejoin != VoiceRejoinState::Inactive { 96. }
            else if state.voice_connected || state.voice_connecting { layout.call + 4. }
            else { 0. }
        + if !state.voice_error.is_empty() { if compact { 86. } else { 122. } } else { 0. }
}
// Rebuild used as a reference in the synthetic tests.
#[cfg(test)]
fn navigation_rows(state: &AppSnapshot) -> Vec<NavigationRow<'_>> {
    if !state.selected_guild_id.is_empty() {
        let hidden = state.guilds.iter().find(|guild|guild.id==state.selected_guild_id)
            .is_some_and(|guild|guild.guild_notifications.hide_muted_channels);
        if !hidden { return state.channels.iter().map(NavigationRow::Item).collect(); }
        let index = state.channels.iter().map(|item|(item.id.as_str(),item)).collect::<HashMap<_,_>>();
        let mut protected = HashSet::new();
        let mut selected = index.get(state.selected_channel_id.as_str()).copied();
        for _ in 0..16 {
            let Some(channel) = selected else { break; };
            protected.insert(channel.id.as_str());
            selected = index.get(channel.parent_id.as_str()).copied();
        }
        return state.channels.iter().filter(|item| !hidden_muted_channel(item,&index,&protected)).map(NavigationRow::Item).collect();
    }
    let mut rows = Vec::with_capacity(state.direct_messages.len() + 3);
    for (label, category) in [("LLAMADAS", 0), ("FIJADOS", 1), ("CONVERSACIONES", 2)] {
        let matches = |item: &&NavItem| match category {
            0 => item.has_active_call,
            1 => item.is_pinned && !item.has_active_call,
            _ => !item.is_pinned && !item.has_active_call,
        };
        if category == 2 || state.direct_messages.iter().any(|item| matches(&item)) {
            rows.push(NavigationRow::Section(label));
            rows.extend(
                state
                    .direct_messages
                    .iter()
                    .filter(matches)
                    .map(NavigationRow::Item),
            );
        }
    }
    rows
}
fn hidden_muted_channel(item: &NavItem, index: &HashMap<&str,&NavItem>, protected: &HashSet<&str>) -> bool {
    // Keep the open channel and its category reachable. A category mute also
    // hides its descendants; bounded traversal tolerates malformed cycles.
    if protected.contains(item.id.as_str()) { return false; }
    let mut current = Some(item);
    for _ in 0..16 {
        let Some(channel) = current else { break; };
        if channel.is_muted { return true; }
        current = index.get(channel.parent_id.as_str()).copied();
    }
    false
}
fn member_group(member: &ChannelMember) -> &str {
    match member.presence.as_str() {
        "" => if member.hoist_role_id.is_empty(){"unknown"}else{&member.hoist_role_id},
        "offline" | "invisible" => "offline",
        _ => {
            if member.hoist_role_id.is_empty() {
                "online"
            } else {
                &member.hoist_role_id
            }
        }
    }
}
#[cfg(test)]
enum MemberListRow<'a> {
    Section { label: String, color: i32 },
    Member(&'a ChannelMember),
}
#[cfg(test)]
fn member_rows<'a>(state: &AppSnapshot, members: &'a [ChannelMember]) -> Vec<MemberListRow<'a>> {
    if state.selected_guild_id.is_empty() {
        return members.iter().map(MemberListRow::Member).collect();
    }
    let mut groups: Vec<(&str, Vec<&ChannelMember>)> = Vec::new();
    for member in members {
        let key = member_group(member);
        if let Some((_, group)) = groups.iter_mut().find(|(id, _)| *id == key) {
            group.push(member);
        } else {
            groups.push((key, vec![member]));
        }
    }
    groups.sort_by_key(|(key,_)|match *key {
        "online"=>(1,0),"offline"=>(2,0),"unknown"=>(3,0),
        _=>(0,state.guild_roles.iter().position(|role|role.id==*key).unwrap_or(usize::MAX)),
    });
    let mut rows = Vec::with_capacity(members.len() + groups.len());
    for (key, group) in groups {
        let supplied = state.guild_member_groups.iter().find(|g| g.id == key);
        let role = state.guild_roles.iter().find(|r| r.id == key);
        let name = supplied
            .map(|g| g.name.as_str())
            .filter(|name| !name.is_empty())
            .or_else(|| role.map(|r| r.name.as_str()))
            .unwrap_or(match key {
                "online" => "En línea",
                "offline" => "Desconectados",
                _ => "Estado no disponible",
            });
        let count = group
            .len()
            .max(supplied.map(|g| g.count.max(0) as usize).unwrap_or(0));
        rows.push(MemberListRow::Section {
            label: format!("{} — {}", name.to_uppercase(), count),
            color: role
                .map(|r| r.color)
                .or_else(|| supplied.map(|g| g.color))
                .unwrap_or(0),
        });
        rows.extend(group.into_iter().map(MemberListRow::Member));
    }
    rows
}
#[derive(Clone, Copy)]
pub(super) enum Icon {
    Phone,
    Video,
    Screen,
    Chat,
    Pin,
    Members,
    AddMember,
    Mic,
    Headphones,
    Soundboard,
    Activity,
    Settings,
    Search,
    Menu,
    More,
    Mail,
    Person,
    Plus,
    Close,
    Minimize,
    Maximize,
    HangUp,
    Channel,
    Speaker,
    Chevron,
    Check,
}
pub(super) fn icon_button(
    ui: &mut egui::Ui,
    icon: Icon,
    size: f32,
    disabled: bool,
    slash: bool,
) -> egui::Response {
    icon_button_styled(ui, icon, size, disabled, slash, None, "")
}

pub(super) fn icon_button_styled(
    ui: &mut egui::Ui,
    icon: Icon,
    size: f32,
    disabled: bool,
    slash: bool,
    fill: Option<Color32>,
    label: &str,
) -> egui::Response {
    let enabled = !disabled && ui.is_enabled();
    let (rect, response) = ui.allocate_exact_size(
        Vec2::splat(size),
        if enabled { egui::Sense::click() } else { egui::Sense::hover() },
    );
    if !label.is_empty() {
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    }
    let response = if label.is_empty() {
        response
    } else {
        response.on_hover_text(label)
    };
    let response = if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response };
    let p = ui.painter();
    let color = if !enabled {
        ui.visuals().weak_text_color()
    } else if matches!(icon, Icon::HangUp) || matches!(icon, Icon::Video) && fill.is_some() {
        Color32::WHITE
    } else if matches!(icon, Icon::Plus) && size >= 44. {
        if ui.visuals().dark_mode { Color32::from_rgb(134, 225, 188) } else { Color32::from_rgb(18, 99, 68) }
    } else {
        ui.visuals().text_color()
    };
    let fill = if enabled && response.hovered() {
        Some(fill.map_or(ui.visuals().widgets.hovered.weak_bg_fill, |color| {
            let toward = if matches!(icon, Icon::HangUp | Icon::Video) || ui.visuals().dark_mode {
                Color32::WHITE
            } else {
                Color32::BLACK
            };
            color.lerp_to_gamma(toward, 0.13)
        }))
    } else {
        fill
    };
    if let Some(fill) = fill {
        p.rect_filled(rect, if size >= 44. && matches!(icon, Icon::Plus) { 22. } else { 8. }, fill);
    }
    if enabled && response.has_focus() {
        p.rect_stroke(rect, 8., ui.visuals().selection.stroke, egui::StrokeKind::Inside);
    }
    paint_icon(p, rect, icon, color, slash);
    response
}

pub(super) fn paint_icon(p: &egui::Painter, rect: egui::Rect, icon: Icon, color: Color32, slash: bool) {
    let size = rect.width().min(rect.height());
    let glyph_size = match icon {
        Icon::Minimize | Icon::Maximize => 11.,
        Icon::Close if size < 30. => 12.,
        _ => (size * 0.58).min(24.),
    };
    let r = egui::Rect::from_center_size(rect.center(), Vec2::splat(glyph_size));
    let stroke = egui::Stroke::new(1.5_f32, color);
    let point = |x: f32, y: f32| {
        egui::pos2(
            r.left() + r.width() * x / 24.,
            r.top() + r.height() * y / 24.,
        )
    };
    let line =
        |a: (f32, f32), b: (f32, f32)| p.line_segment([point(a.0, a.1), point(b.0, b.1)], stroke);
    match icon {
        Icon::Phone => {
            super::icons::paint_call(p, r, color);
        }
        Icon::HangUp => {
            super::icons::paint_hang_up(p, r, color);
        }
        Icon::Channel => {
            line((9., 3.), (5., 21.));
            line((18., 3.), (14., 21.));
            line((3., 9.), (22., 9.));
            line((2., 15.), (21., 15.));
        }
        Icon::Speaker => {
            p.add(egui::Shape::closed_line(vec![
                point(2., 9.), point(6., 9.), point(11., 5.), point(11., 19.),
                point(6., 15.), point(2., 15.),
            ], stroke));
            p.add(egui::Shape::line(vec![point(15., 8.), point(17., 12.), point(15., 16.)], stroke));
            p.add(egui::Shape::line(vec![point(19., 5.), point(22., 12.), point(19., 19.)], stroke));
        }
        Icon::Chevron => {
            if slash {
                line((9., 5.), (16., 12.));
                line((16., 12.), (9., 19.));
            } else {
                line((5., 9.), (12., 16.));
                line((12., 16.), (19., 9.));
            }
        }
        Icon::Soundboard => {
            for (x, height) in [(3., 3.), (7.5, 7.), (12., 10.), (16.5, 5.), (21., 2.)] {
                p.line_segment([point(x, 12. - height), point(x, 12. + height)], egui::Stroke::new(2.4, color));
            }
        }
        Icon::Check => {
            line((4., 12.), (10., 18.));
            line((10., 18.), (21., 6.));
        }
        Icon::Search => {
            p.circle_stroke(point(10., 10.), r.width() * 0.30, stroke);
            line((15., 15.), (22., 22.));
        }
        Icon::Menu => {
            for y in [6., 12., 18.] {
                line((2., y), (22., y));
            }
        }
        Icon::More => {
            for x in [4., 12., 20.] {
                p.circle_filled(point(x, 12.), 1.2, color);
            }
        }
        Icon::Mail => {
            p.rect_stroke(egui::Rect::from_min_max(point(2., 6.), point(22., 19.)), 1., stroke, egui::StrokeKind::Inside);
            line((2., 7.), (12., 13.));
            line((12., 13.), (22., 7.));
        }
        Icon::Person => {
            p.circle_stroke(point(12., 7.), r.width() * 0.21, stroke);
            p.add(egui::Shape::line(vec![
                point(3., 22.), point(5., 16.), point(8., 14.), point(16., 14.),
                point(19., 16.), point(21., 22.),
            ], stroke));
        }
        Icon::Plus => {
            line((3., 12.), (21., 12.));
            line((12., 3.), (12., 21.));
        }
        Icon::Close => {
            line((6., 6.), (18., 18.));
            line((18., 6.), (6., 18.));
        }
        Icon::Minimize => {
            line((3., 12.), (21., 12.));
        }
        Icon::Maximize => {
            p.rect_stroke(egui::Rect::from_min_max(point(6., 6.), point(18., 18.)), 0., stroke, egui::StrokeKind::Inside);
        }
        Icon::Video => {
            p.rect_stroke(
                egui::Rect::from_min_max(point(2., 5.), point(16., 19.)),
                1.,
                stroke,
                egui::StrokeKind::Inside,
            );
            p.add(egui::Shape::closed_line(
                vec![
                    point(16., 9.),
                    point(23., 5.),
                    point(23., 19.),
                    point(16., 15.),
                ],
                stroke,
            ));
        }
        Icon::Screen => {
            p.rect_stroke(egui::Rect::from_min_max(point(2.,3.),point(22.,17.)),1.,stroke,egui::StrokeKind::Inside);
            line((12.,17.),(12.,22.));line((6.,22.),(18.,22.));
        }
        Icon::Chat => {
            p.add(egui::Shape::closed_line(vec![point(3.,3.),point(21.,3.),point(21.,17.),
                point(11.,17.),point(5.,22.),point(5.,17.),point(3.,17.)],stroke));
            line((7.,8.),(17.,8.));line((7.,12.),(15.,12.));
        }
        Icon::Pin => super::icons::paint_pin(p, r, color),
        Icon::Members | Icon::AddMember => {
            p.circle_stroke(point(9., 7.), r.width() * 0.15, stroke);
            p.add(egui::Shape::line(
                vec![
                    point(2., 22.),
                    point(3., 16.),
                    point(6., 14.),
                    point(12., 14.),
                    point(16., 17.),
                    point(16., 22.),
                ],
                stroke,
            ));
            if matches!(icon, Icon::AddMember) {
                line((19., 9.), (19., 19.));
                line((14., 14.), (24., 14.));
            } else {
                p.circle_stroke(point(19., 6.), r.width() * 0.11, stroke);
                line((20., 12.), (23., 17.));
                line((23., 17.), (23., 22.));
            }
        }
        Icon::Mic => {
            p.rect_stroke(
                egui::Rect::from_min_max(point(8., 1.), point(16., 15.)),
                5.,
                stroke,
                egui::StrokeKind::Inside,
            );
            p.add(egui::Shape::line(
                vec![
                    point(4., 10.),
                    point(5., 16.),
                    point(9., 19.),
                    point(15., 19.),
                    point(19., 16.),
                    point(20., 10.),
                ],
                stroke,
            ));
            line((12., 19.), (12., 23.));
            line((7., 23.), (17., 23.));
        }
        Icon::Headphones => {
            p.add(egui::Shape::line(
                vec![
                    point(2., 21.),
                    point(2., 11.),
                    point(4., 5.),
                    point(9., 2.),
                    point(15., 2.),
                    point(20., 5.),
                    point(22., 11.),
                    point(22., 21.),
                ],
                stroke,
            ));
            p.rect_stroke(
                egui::Rect::from_min_max(point(2., 12.), point(7., 22.)),
                1.,
                stroke,
                egui::StrokeKind::Inside,
            );
            p.rect_stroke(
                egui::Rect::from_min_max(point(17., 12.), point(22., 22.)),
                1.,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        Icon::Activity => {
            p.add(egui::Shape::closed_line(
                vec![
                    point(5., 5.),
                    point(19., 5.),
                    point(23., 19.),
                    point(20., 22.),
                    point(14., 17.),
                    point(10., 17.),
                    point(4., 22.),
                    point(1., 19.),
                ],
                stroke,
            ));
            line((7., 8.), (7., 14.));
            line((4., 11.), (10., 11.));
            p.circle_filled(point(16., 10.), 1.2, color);
            p.circle_filled(point(19., 13.), 1.2, color);
        }
        Icon::Settings => {
            p.circle_stroke(point(12., 12.), r.width() * 0.24, stroke);
            p.circle_stroke(point(12., 12.), r.width() * 0.43, stroke);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::TAU / 8.;
                line(
                    (12. + a.cos() * 9., 12. + a.sin() * 9.),
                    (12. + a.cos() * 12., 12. + a.sin() * 12.),
                );
            }
        }
    }
    if slash {
        p.line_segment(
            [point(1., 23.), point(23., 1.)],
            egui::Stroke::new(2.6_f32, Color32::from_rgb(242, 63, 67)),
        );
    }
}
impl NotDiscordUi {
    fn paint_identity_parts(
        &mut self,
        ui: &egui::Ui,
        rect: egui::Rect,
        parts: Vec<IdentityPart<'_>>,
        font: egui::FontId,
        color: Color32,
    ) {
        let painter = ui.painter().with_clip_rect(rect);
        let mut x = rect.left();
        for part in parts {
            match part {
                IdentityPart::Text(galley) => {
                    let position = egui::pos2(x, rect.center().y - galley.size().y / 2.);
                    x += galley.size().x;
                    painter.galley(position, galley, color);
                }
                IdentityPart::Emoji(emoji) => {
                    let image = egui::Rect::from_center_size(
                        egui::pos2(x + font.size / 2., rect.center().y),
                        egui::Vec2::splat(font.size),
                    );
                    if ui.is_rect_visible(image) {
                        let width = self.emoji_raster_width(ui, image.intersect(rect), font.size, EmojiQuality::Ordinary);
                        let (texture, failed) =
                            self.unicode_emoji_texture(ui.ctx(), emoji, width);
                        if let Some(texture) = texture {
                            painter.image(
                                texture.id(),
                                image,
                                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                                Color32::WHITE,
                            );
                        } else if failed {
                            painter.text(
                                image.center(),
                                egui::Align2::CENTER_CENTER,
                                emoji,
                                font.clone(),
                                color,
                            );
                        } else {
                            for offset in [-0.18, 0., 0.18] {
                                painter.circle_filled(
                                    image.center() + egui::vec2(font.size * offset, 0.),
                                    (font.size * 0.045).max(1.),
                                    self.theme.muted.gamma_multiply(0.45),
                                );
                            }
                        }
                    }
                    x += font.size;
                }
            }
        }
    }

    pub(super) fn paint_identity_emojis(
        &mut self,
        ui: &egui::Ui,
        rect: egui::Rect,
        text: &str,
        size: f32,
        color: Color32,
    ) -> f32 {
        let font = egui::FontId::proportional(size);
        let (parts, width) = identity_parts(ui, text, font.clone(), color, rect.width());
        self.paint_identity_parts(ui, rect, parts, font, color);
        width
    }

    pub(super) fn identity_button(
        &mut self,
        ui: &mut egui::Ui,
        text: &str,
        size: f32,
    ) -> egui::Response {
        if !self.prefs.color_name_emojis || !contains_color_emoji(text) {
            return ui.add(
                egui::Label::new(theme::author_text(text, size))
                    .truncate()
                    .sense(egui::Sense::click()),
            );
        }
        let font = theme::author_font_id(size);
        let color = self.theme.ink;
        let (parts, width) = identity_parts(ui, text, font.clone(), color, ui.available_width());
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(width, size + 3.), egui::Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), text)
        });
        self.paint_identity_parts(ui, rect, parts, font, color);
        response.on_hover_text(text)
    }

    fn identity_focus(&self, ui: &egui::Ui, response: &egui::Response) {
        if response.enabled() && response.has_focus() {
            ui.painter().rect_stroke(
                response.rect.shrink(1.),
                5.,
                egui::Stroke::new(1.5_f32, self.theme.accent),
                egui::StrokeKind::Inside,
            );
        }
    }

    fn identity_highlight(
        &self,
        rect: egui::Rect,
        surface: Color32,
        palette: Option<NameplatePalette>,
    ) -> egui::Shape {
        let tint = palette
            .filter(|_| !self.prefs.lightweight_appearance)
            .and_then(|palette| {
                theme::nameplate_tint(
                    palette,
                    surface,
                    &[self.theme.ink, self.theme.muted],
                )
            });
        let Some(tint) = tint else {
            return egui::Shape::rect_filled(rect, 8., surface);
        };
        // Use the same radius as plain rows. Paired vertices avoid
        // overlapping translucent edges and need no texture.
        let radius = rect.size().min_elem().clamp(0., 16.) * 0.5;
        let mut mesh = egui::Mesh::default();
        let arc = [(0., 1.), (0.08, 0.62), (0.29, 0.29), (0.62, 0.08), (1., 0.)];
        let left = arc.iter().map(|(x, y)| (rect.left() + radius*x, radius*y, surface));
        let right = arc.iter().rev().map(|(x, y)| (rect.right() - radius*x, radius*y, tint));
        for (i, (x, inset, color)) in left.chain(right).enumerate() {
            mesh.colored_vertex(egui::pos2(x, rect.top()+inset), color);
            mesh.colored_vertex(egui::pos2(x, rect.bottom()-inset), color);
            if i > 0 {
                let n = 2 * i as u32;
                mesh.add_triangle(n-2, n, n+1);
                mesh.add_triangle(n-2, n+1, n-1);
            }
        }
        egui::Shape::mesh(mesh)
    }

    fn server_tag_size(&self, ui: &egui::Ui, tag: &ServerTag) -> egui::Vec2 {
        let label = ui.painter().layout_no_wrap(
            tag.text.clone(),
            egui::FontId::proportional(11.),
            self.theme.ink,
        );
        let badge_width = if !self.prefs.lightweight_appearance && tag.badge.is_some() {
            17.
        } else {
            0.
        };
        egui::vec2(label.size().x + 10. + badge_width, 17.)
    }

    fn paint_server_tag(&mut self, ui: &mut egui::Ui, rect: egui::Rect, tag: &ServerTag) {
        if !ui.is_rect_visible(rect) {
            return;
        }
        let painter = ui.painter();
        painter.rect_filled(rect, 4., self.theme.selected);
        let mut left = rect.left() + 5.;
        if !self.prefs.lightweight_appearance {
            if let Some(badge) = tag.badge.as_deref().filter(|hash| {
                hash.len() == 32
                    && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
                    && notdiscord_core::parsing::valid_id(&tag.guild_id)
            }) {
                let url = format!(
                    "https://cdn.discordapp.com/clan-badges/{}/{badge}.png?size=32",
                    tag.guild_id
                );
                let icon = egui::Rect::from_center_size(
                    egui::pos2(left + 7., rect.center().y),
                    egui::Vec2::splat(14.),
                );
                if let Some(texture) = self.pictures.texture_sized(&url, 32) {
                    painter.image(
                        texture.id(),
                        icon,
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                        Color32::WHITE,
                    );
                }
                left += 17.;
            }
        }
        painter.text(
            egui::pos2(left, rect.center().y),
            egui::Align2::LEFT_CENTER,
            &tag.text,
            egui::FontId::proportional(11.),
            self.theme.ink,
        );
        let label = format!("Etiqueta de servidor {}", tag.text);
        let response = ui.interact(
            rect,
            ui.id()
                .with(("server-tag", rect.min.x.to_bits(), rect.min.y.to_bits())),
            egui::Sense::hover(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Label, ui.is_enabled(), &label)
        });
        response.on_hover_text(label);
    }

    pub(super) fn server_tag_inline(&mut self, ui: &mut egui::Ui, tag: Option<&ServerTag>) {
        if let Some(tag) = tag.filter(|_| self.prefs.show_server_tags) {
            let size = self.server_tag_size(ui, tag);
            if size.x <= ui.available_width() {
                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                self.paint_server_tag(ui, rect, tag);
            }
        }
    }

    pub(super) fn fitted_identity(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        text: &str,
        size: f32,
        color: Color32,
        tag: Option<&ServerTag>,
    ) {
        let font = if size >= 15. { theme::author_font_id(size) }
            else { egui::FontId::proportional(size) };
        self.identity_with_font(ui, rect, text, font, color, tag);
    }

    fn identity_with_font(&mut self, ui: &mut egui::Ui, rect: egui::Rect, text: &str,
        font: egui::FontId, color: Color32, tag: Option<&ServerTag>) {
        let mut name_rect = rect;
        let tag = tag.filter(|_| self.prefs.show_server_tags).and_then(|tag| {
            let tag_size = self.server_tag_size(ui, tag);
            if rect.width() < tag_size.x + 42. {
                return None;
            }
            name_rect.max.x -= tag_size.x + 6.;
            Some((tag, tag_size))
        });
        let end = if self.prefs.color_name_emojis
            && contains_color_emoji(text)
            && ui.is_rect_visible(name_rect)
        {
            let (parts, width) = identity_parts(ui, text, font.clone(), color, name_rect.width());
            self.paint_identity_parts(ui, name_rect, parts, font, color);
            ui.interact(
                name_rect,
                ui.id().with(("identity", rect.min.x.to_bits(), rect.min.y.to_bits())),
                egui::Sense::hover(),
            ).on_hover_text(text);
            name_rect.left() + width
        } else {
            let (_, width) = fitted_text_width(ui, name_rect, text, font, color);
            name_rect.left() + width
        };
        if let Some((tag, tag_size)) = tag {
            let tag_rect = egui::Rect::from_center_size(
                egui::pos2(
                    end.min(name_rect.right()) + 6. + tag_size.x / 2.,
                    rect.center().y,
                ),
                tag_size,
            );
            self.paint_server_tag(ui, tag_rect, tag);
        }
    }
    fn presence_line(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        status: &str,
        emoji: Option<&StatusEmoji>,
        activities: &[PresenceActivity],
        activity_fallback: &str,
        presence_fallback: &str,
    ) {
        let custom = has_status(status, emoji);
        let mut badges: Vec<(bool, String)> = Vec::new();
        for current in activities.iter().filter(|current| current.kind != 4) {
            let music = current.kind == 2;
            let details = activity(current);
            if let Some((_, text)) = badges.iter_mut().find(|(kind, _)| *kind == music) {
                text.push('\n');
                text.push_str(&details);
            } else {
                badges.push((music, details));
            }
        }
        if badges.is_empty() && !activity_fallback.is_empty() {
            badges.push((
                activity_fallback.starts_with('♫') || activity_fallback.contains("Spotify"),
                activity_fallback.to_string(),
            ));
        }
        let detail = if custom {
            if status.trim().is_empty() {
                presence_fallback.to_string()
            } else {
                status.to_string()
            }
        } else {
            badges
                .first()
                .map(|(_, text)| text.lines().next().unwrap_or("").to_string())
                .unwrap_or_else(|| presence_fallback.to_string())
        };
        let mut left = rect.left();
        if let Some(emoji) = emoji {
            let picture = egui::Rect::from_center_size(
                egui::pos2(left + 7., rect.center().y),
                egui::vec2(14., 14.),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(picture)
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    self.emoji(ui, emoji, 14.);
                },
            );
            left += 18.;
        }
        for (index, (music, tooltip)) in badges.iter().take(if custom { 2 } else { 1 }).enumerate()
        {
            let icon = egui::Rect::from_center_size(
                egui::pos2(left + 7., rect.center().y),
                egui::vec2(14., 14.),
            );
            paint_activity(ui, icon, *music);
            ui.interact(
                icon,
                ui.id().with(("activity", index, rect.top().to_bits())),
                egui::Sense::hover(),
            )
            .on_hover_text(tooltip);
            left += 18.;
        }
        let text_rect = egui::Rect::from_min_max(
            egui::pos2(left.min(rect.right()), rect.top()),
            rect.right_bottom(),
        );
        self.fitted_identity(ui, text_rect, &detail, 12., self.theme.muted, None);
    }
    pub(super) fn draw_shell(&mut self, ctx: &egui::Context, state: &AppSnapshot) {
        let desktop = self.prefs.discord_layout;
        let layout = ShellLayout::new(desktop);
        let viewport_width = ctx.content_rect().width();
        let narrow = viewport_width < layout.narrow_at;
        let navigation_folded = egui::Id::new("shell-folded-navigation");
        let nav_open = !narrow || !ctx.data(|data| data.get_temp(navigation_folded).unwrap_or(true));
        let nav_width = if narrow {
            layout.navigation.min((viewport_width - layout.rail - 240.).max(176.))
        } else {
            layout.navigation
        };
        let title = if state.selected_guild_id.is_empty() {
            crate::updates::installed_label()
        } else {
            state
                .guilds
                .iter()
                .find(|g| g.id == state.selected_guild_id)
                .map(|g| g.name.clone())
                .map(|name|format!("{} · {}",crate::updates::installed_label(),name))
                .unwrap_or_else(crate::updates::installed_label)
        };
        let caption = if state.channel_name.is_empty() {
            title.clone()
        } else {
            format!("{title} — {}", state.channel_name)
        };
        if self.window_title != caption {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(caption.clone()));
            self.window_title = caption.clone();
        }
        egui::TopBottomPanel::top("window-chrome")
            .exact_height(layout.chrome)
            .frame(
                egui::Frame::new()
                    .fill(self.theme.chrome)
                    .inner_margin(egui::Margin::symmetric(16, 0)),
            )
            .show(ctx, |ui| {
                if self.background_blocked() || super::autoscroll::cancelling(ui.ctx()) { ui.disable(); }
                ui.horizontal_centered(|ui| {
                    self.logo(ui, 20.)
                        .on_hover_text(format!("{} · {}", state.connection, state.status));
                    let drag = ui.allocate_response(
                        egui::vec2((ui.available_width() - 112.).max(0.), layout.chrome),
                        egui::Sense::click_and_drag(),
                    );
                    drag.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, ui.is_enabled(), &caption));
                    if desktop {
                        self.desktop_caption(ui, drag.rect, state);
                    } else {
                        fitted_text(ui, drag.rect, crate::brand::NAME, 12., self.theme.ink);
                    }
                    if drag.drag_started() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag)
                    }
                    if drag.double_clicked() {
                        let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
                    }
                    ui.spacing_mut().item_spacing.x = 4.;
                    let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                    for (icon, label, action) in [
                        (Icon::Minimize, "Minimizar", egui::ViewportCommand::Minimized(true)),
                        (Icon::Maximize, if max { "Restaurar" } else { "Maximizar" }, egui::ViewportCommand::Maximized(!max)),
                        (Icon::Close, "Cerrar ventana", egui::ViewportCommand::Close),
                    ] {
                        if icon_button(ui, icon, 28., false, false).on_hover_text(label).clicked() {
                            ctx.send_viewport_cmd(action);
                        }
                    }
                });
            });
        if state.network_safety != notdiscord_core::safety::SafetyState::Allowed {
            egui::TopBottomPanel::top("network-safety-banner")
                .frame(
                    egui::Frame::new()
                        .fill(self.theme.panel)
                        .stroke(egui::Stroke::new(1.0_f32, self.theme.line))
                        .inner_margin(egui::Margin::symmetric(12, 8)),
                )
                .show(ctx, |ui| {
                if self.background_blocked() || super::autoscroll::cancelling(ui.ctx()) { ui.disable(); }
                    ui.horizontal_wrapped(|ui| {
                        ui.label(&state.network_safety_message);
                        if ui.button("Abrir Discord").clicked() {
                            self.simple("open-security-help");
                        }
                        if state.network_safety
                            == notdiscord_core::safety::SafetyState::AuthenticationRequired
                            && ui.button("Iniciar sesión").clicked()
                        {
                            self.simple("login");
                        }
                        if state.network_safety
                            == notdiscord_core::safety::SafetyState::SynchronizationRequired
                            && ui.button("Volver a conectar").clicked()
                        {
                            self.simple("login");
                        }
                    });
                });
        }
        let notice_top = ctx.available_rect().top();
        let compact_footer = ctx.content_rect().height() < 420.;
        let update_visible = self.updater.control_visible();
        let footer_required = left_footer_height(state, compact_footer, update_visible, layout);
        let footer_height = footer_required + layout.account_inset;
        let compact_account = narrow && footer_required == layout.account;
        if narrow && !compact_account {
            egui::TopBottomPanel::bottom("narrow-account-space")
                .exact_height(footer_height)
                .frame(egui::Frame::new().fill(self.theme.header))
                .show(ctx, |_| {});
        }
        let tile = if desktop { 40. } else { 44. };
        let rail = egui::SidePanel::left("server-rail")
            .exact_width(layout.rail)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(self.theme.rail)
                    .inner_margin(egui::Margin::symmetric(if desktop { 8 } else { 10 }, 8)),
            )
            .show(ctx, |ui| {
                if self.background_blocked() || super::autoscroll::cancelling(ui.ctx()) { ui.disable(); }
                let footer = if narrow && !compact_account { 0. } else { footer_height };
                let available = ui.available_rect_before_wrap();
                let reserved = egui::Rect::from_min_max(available.min, egui::pos2(available.right(), (available.bottom() - footer).max(available.top())));
                let mut content = ui.new_child(egui::UiBuilder::new().id_salt("rail-content").max_rect(reserved));
                let ui = &mut content;
                ui.set_clip_rect(ui.clip_rect().intersect(reserved));
                #[cfg(test)] ctx.data_mut(|data| data.insert_temp(egui::Id::new("rail-reserved-rect"), ui.clip_rect()));
                // Both nested scroll areas share the rail's reserved gutter.
                // Floating bars keep either one from reserving another gutter;
                // the 56-point tiles end before the 8-point scrollbar track.
                ui.spacing_mut().scroll.floating = true;
                ui.spacing_mut().scroll.floating_allocated_width = 0.;
                theme::vertical_scroll(ui)
                    .id_salt("server-scroll")
                    .auto_shrink([false, true])
                    .max_height(ui.available_height().max(0.))
                    .show(ui, |ui| {
                        let (home_rect, home) = ui.allocate_exact_size(Vec2::splat(tile + 8.), egui::Sense::click());
                        let home_selected = state.selected_guild_id.is_empty();
                        home.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, ui.is_enabled(), home_selected, "Inicio"));
                        if desktop {
                            self.desktop_rail_indicator(ui, home_rect, home_selected, home.hovered(), false);
                            ui.painter().rect_filled(home_rect.shrink(2.), 15.,
                                if home_selected { self.theme.selected } else if home.hovered() { self.theme.hover } else { self.theme.header });
                        } else if home.hovered() {
                            ui.painter().rect_filled(home_rect, 26., self.theme.hover);
                        }
                        self.identity_focus(ui, &home);
                        let inset = if desktop { 8. } else { 4. };
                        let home_logo = ui
                            .scope_builder(
                                egui::UiBuilder::new()
                                    .max_rect(home_rect.shrink(inset))
                                    .layout(Layout::left_to_right(Align::Center)),
                                |ui| self.logo(ui, home_rect.width() - 2. * inset),
                            )
                            .inner;
                        if home
                            .union(home_logo)
                            .on_hover_text("Inicio · mensajes y amigos")
                            .clicked()
                        {
                            self.send("guild", "", "", "", "");
                        }
                        ui.advance_cursor_after_rect(home_rect);
                        ui.add_space(8.);
                        let mut call_ids = HashSet::new();
                        for item in state.direct_messages.iter().filter(|d| d.has_active_call) {
                            call_ids.insert(item.id.clone());
                            let r = self.rail_item(
                                ui,
                                item,
                                tile,
                                item.id == state.selected_channel_id,
                                true,
                                item.mention_count,
                            );
                            if r.clicked() {
                                self.navigate(item);
                            }
                            self.nav_context_menu(&r,item,state);
                        }
                        let mut attention_seen = call_ids.clone();
                        for call in state
                            .incoming_calls
                            .iter()
                            .filter(|c| c.kind != "guild" && !call_ids.contains(&c.channel_id))
                        {
                            if !attention_seen.insert(call.channel_id.clone()) {
                                continue;
                            }
                            let nav = NavItem {
                                id: call.channel_id.clone(),
                                name: call.channel_name.clone(),
                                kind: call.kind.clone(),
                                icon_url: call.icon_url.clone(),
                                recipient_avatars: call
                                    .participants
                                    .iter()
                                    .filter_map(|p| p.avatar_url.clone())
                                    .take(4)
                                    .collect(),
                                ..Default::default()
                            };
                            let r = self.rail_item(
                                ui,
                                &nav,
                                tile,
                                call.channel_id == state.selected_channel_id,
                                true,
                                1,
                            );
                            if r.clicked() {
                                self.send("channel", &call.channel_id, "", "", "");
                            }
                        }
                        for item in state
                            .direct_messages
                            .iter()
                            .filter(|d| d.unread && !attention_seen.contains(&d.id))
                        {
                            let r = self.rail_item(
                                ui,
                                item,
                                tile,
                                item.id == state.selected_channel_id,
                                false,
                                item.mention_count.max(1),
                            );
                            if r.clicked() {
                                self.navigate(item);
                            }
                            self.nav_context_menu(&r,item,state);
                        }
                        ui.separator();
                        let mut order=super::server_order::State::load(ui.ctx(),&self.data_dir,state);
                        let indices=order.indices(&state.guilds);
                        let mut guild_scroll=theme::vertical_scroll(ui)
                            .id_salt("guilds")
                            .auto_shrink([false, true])
                            .show_rows(ui, tile + 8., indices.len(), |ui, range| {
                                for index in range {
                                    let guild=&state.guilds[indices[index]];
                                    ui.push_id(("guild-row",&guild.id),|ui| {
                                        let count = if desktop { guild.mention_count } else { i32::from(guild.unread) };
                                        let r = self.rail_item(ui, guild, tile, guild.id == state.selected_guild_id, false, count);
                                        super::autoscroll::allow_primary_row(ui,&r);
                                        order.row(&r,&guild.id);
                                        if r.clicked() && !order.dragging() && !r.dragged() {
                                            self.send("guild",&guild.id,"","","");
                                        }
                                        self.nav_context_menu(&r,guild,state);
                                    });
                                }
                            });
                        if let Err(error)=order.finish(ui,&mut guild_scroll,&self.data_dir){self.error=error;}
                        order.store(ui.ctx());
                        ui.add_space(4.);
                        if desktop {
                            let (rect, _) = ui.allocate_exact_size(Vec2::splat(tile + 8.), egui::Sense::hover());
                            ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink(2.)), |ui| {
                                if icon_button_styled(ui, Icon::Plus, tile + 4., false, false,
                                    Some(self.theme.header), "Unirse con invitación").clicked()
                                {
                                    self.open_invitation();
                                }
                            });
                            ui.advance_cursor_after_rect(rect);
                        } else if icon_button_styled(ui, Icon::Plus, 44., false, false,
                            Some(self.theme.header), "Unirse con invitación").clicked()
                        {
                            self.open_invitation();
                        }
                    });
            });
        let draw_header = |this: &mut Self| egui::TopBottomPanel::top("header")
            .exact_height(layout.header)
            .frame(
                egui::Frame::new()
                    .fill(this.theme.header)
                    .inner_margin(egui::Margin::symmetric(16, 0)),
            )
            .show(ctx, |ui| {
                if this.background_blocked() || super::autoscroll::cancelling(ui.ctx()) {
                    ui.disable();
                }
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.;
                    if narrow {
                        let label = if nav_open { "Plegar conversaciones" } else { "Mostrar conversaciones" };
                        let toggle = icon_button_styled(ui, Icon::Menu, 36., false, false, nav_open.then_some(this.theme.selected), label);
                        let escape = nav_open && ui.is_enabled() && !this.search_open && !egui::Popup::is_any_open(ctx)
                            && ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
                        if toggle.clicked() || escape {
                            ctx.data_mut(|data| data.insert_temp(navigation_folded, nav_open));
                            if escape {
                                toggle.request_focus();
                            }
                        }
                    } else if !desktop {
                        let heading = if state.selected_guild_id.is_empty() {
                            "Mensajes directos"
                        } else {
                            state.guilds.iter().find(|guild| guild.id == state.selected_guild_id)
                                .map(|guild| guild.name.as_str()).unwrap_or("Canales")
                        };
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(NAV_WIDTH - 8., HEADER_HEIGHT), egui::Sense::hover());
                        this.fitted_identity(ui, rect.translate(egui::vec2(4., 0.)), heading, 16., this.theme.ink, None);
                    }
                    this.draw_header(ui, state);
                });
            });
        let simplified_header = (!desktop).then(|| draw_header(self));
        let navigation = nav_open.then(|| egui::SidePanel::left("conversation-sidebar")
            .exact_width(nav_width)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(self.theme.panel)
                    .inner_margin(egui::Margin::symmetric(if desktop { 8 } else { 12 }, if desktop { 0 } else { 8 })),
            )
            .show(ctx, |ui| {
                if self.background_blocked() || super::autoscroll::cancelling(ui.ctx()) { ui.disable(); }
                let footer = if narrow && !compact_account { 0. } else { footer_height };
                let available = ui.available_rect_before_wrap();
                let reserved = egui::Rect::from_min_max(available.min, egui::pos2(available.right(), (available.bottom() - footer).max(available.top())));
                let mut content = ui.new_child(egui::UiBuilder::new().id_salt("conversation-content").max_rect(reserved));
                let ui = &mut content;
                ui.set_clip_rect(ui.clip_rect().intersect(reserved));
                #[cfg(test)] ctx.data_mut(|data| data.insert_temp(egui::Id::new("navigation-reserved-rect"), ui.clip_rect()));
                if desktop {
                    self.draw_desktop_navigation_header(ui, state, layout.header);
                    ui.spacing_mut().item_spacing.y = 2.;
                    ui.add_space(8.);
                }
                if state.selected_guild_id.is_empty() {
                    for (id, label, icon) in [
                        ("friends", "Amigos", Icon::Members),
                        ("requests", "Solicitudes", Icon::Mail),
                        ("add-friend", "Añadir amigo", Icon::AddMember),
                    ] {
                        if desktop && id == "add-friend" {
                            continue;
                        }
                        if self.navigation_button(ui, icon, label, state.view == id, compact_footer).clicked() {
                            if id == "add-friend" {
                                self.prompt_add_friend();
                            } else {
                                self.send("view", id, "", "", "");
                            }
                        }
                    }
                    ui.add_space(8.);
                    ui.separator();
                    ui.add_space(8.);
                } else if !desktop {
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 30.),
                        egui::Sense::hover(),
                    );
                    fitted_text(ui, rect.shrink2(egui::vec2(8., 0.)), "CANALES", 12., self.theme.muted);
                }
                let navigation = self.shell_rows.navigation(state);
                let mut collapsed = collapsed_categories(ui.ctx(), state);
                theme::vertical_scroll(ui)
                    .id_salt(("channels", &state.selected_guild_id))
                    .max_height(ui.available_height().max(0.))
                    .show_viewport(ui, |ui, viewport| {
                        let mut content_y = 0.;
                        for (position, row) in navigation.rows(state) {
                            match row {
                                NavigationRow::Section(label) => {
                                    let height = if desktop { 28. } else { 36. };
                                    let estimate = height + ui.spacing().item_spacing.y;
                                    if content_y + estimate >= viewport.min.y - 80.
                                        && content_y <= viewport.max.y + 80.
                                    {
                                        let (rect, _) = ui.allocate_exact_size(
                                            egui::vec2(ui.available_width(), height),
                                            egui::Sense::hover(),
                                        );
                                        let mut label_rect = rect.shrink2(egui::vec2(8., 0.));
                                        if label == "CONVERSACIONES" {
                                            let add_rect = egui::Rect::from_center_size(
                                                rect.right_center() - egui::vec2(height / 2., 0.), Vec2::splat(height),
                                            );
                                            label_rect.max.x = add_rect.left() - 4.;
                                            let mut action_ui = ui.new_child(egui::UiBuilder::new()
                                                .id_salt("conversation-add").max_rect(add_rect));
                                            let add = icon_button_styled(
                                                &mut action_ui, Icon::Plus, height, false, false, None, "Abrir conversación",
                                            );
                                            egui::Popup::menu(&add).show(|ui| self.open_conversation_menu(ui));
                                        }
                                        fitted_text(ui, label_rect, label, 12., self.theme.muted);
                                    } else {
                                        ui.add_space(estimate);
                                    }
                                    content_y += estimate;
                                }
                                NavigationRow::Item(item) => {
                                    if collapsed.as_ref().is_some_and(|values| navigation.hidden_by_category(state, values, position)) {
                                        continue;
                                    }
                                    let (flags, base) = nav_metrics(item, self.prefs.compact, self.prefs.spacious, self.prefs.discord_layout);
                                    let mut members = 0;
                                    let mut games = 0;
                                    let mut voice_height = 0.;
                                    if matches!(item.kind.as_str(), "voice" | "stage") {
                                        for member in state.guild_voice_members.iter().filter(|member| {
                                            member.guild_id == state.selected_guild_id && member.channel_id == item.id
                                        }) {
                                            members += 1;
                                            let height = guild_voice_member_height(state, member);
                                            games += u64::from(height > 32.);
                                            voice_height += height + ui.spacing().item_spacing.y;
                                        }
                                    }
                                    let flags = u64::from(flags) | (members << 8) | (games << 32);
                                    let base = base + voice_height;
                                    let estimate = self
                                        .nav_heights
                                        .get(&item.id)
                                        .filter(|(old, _)| *old == flags)
                                        .map(|(_, height)| *height)
                                        .unwrap_or(base + ui.spacing().item_spacing.y);
                                    if content_y + estimate >= viewport.min.y - 80.
                                        && content_y <= viewport.max.y + 80.
                                    {
                                        let start = ui.cursor().top();
                                        self.nav_row(ui, item, state);
                                        if item.kind == "category" {
                                            // A click affects descendants drawn later in this pass.
                                            collapsed = collapsed_categories(ui.ctx(), state);
                                        }
                                        self.draw_guild_voice_members(ui, item, state);
                                        let height = (ui.cursor().top() - start).max(18.);
                                        self.nav_heights.insert(item.id.clone(), (flags, height));
                                        content_y += height;
                                    } else {
                                        ui.add_space(estimate);
                                        content_y += estimate;
                                    }
                                }
                            }
                        }
                    });
                if self.nav_heights.len() > 2048 {
                    let valid = navigation.rows(state)
                        .filter_map(|(_, row)| match row {
                            NavigationRow::Item(item) => Some(item.id.as_str()),
                            _ => None,
                        })
                        .collect::<HashSet<_>>();
                    self.nav_heights.retain(|id, _| valid.contains(id.as_str()));
                }
            }));
        let header = simplified_header.unwrap_or_else(|| draw_header(self));
        let mut members_left = None;
        let dm_sidebar = state.selected_guild_id.is_empty() && state.selected_channel_kind == "dm";
        let sidebar_visible = self.sidebar_preference(state);
        // Left panels have already consumed their actual widths. Budget the
        // remaining space rather than assuming a fixed viewport/rail offset.
        let fits_members = layout.inline_members(ctx);
        if sidebar_visible
            && fits_members
            && state.view == "chat"
            && (dm_sidebar
                || !state.group_members.is_empty()
                || !state.guild_members.is_empty()
                || state.selected_channel_kind == "group"
                || !state.selected_guild_id.is_empty()
                    && state.channel_access.known
                    && state.channel_access.can_view
                    && state.channel_access.can_view_members)
        {
            let members_panel = egui::SidePanel::right("members-sidebar")
                .exact_width(layout.members)
                .resizable(false)
                .frame(
                    egui::Frame::new()
                        .fill(self.theme.panel)
                        .inner_margin(egui::Margin::same(if dm_sidebar { 0 } else if desktop { 10 } else { 16 })),
                )
                .show(ctx, |ui| {
                if self.background_blocked() || super::autoscroll::cancelling(ui.ctx()) { ui.disable(); }
                    if dm_sidebar {
                        self.draw_dm_sidebar(ui, state);
                    } else {
                        self.draw_members(ui, state);
                    }
                });
            members_left = Some(members_panel.response.rect.left());
            member_demand::drawn(ctx, false);
        }
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(self.theme.base)
                    .inner_margin(egui::Margin::symmetric(
                        if desktop || narrow { 16 } else { 20 }, if desktop { 8 } else { 12 },
                    )),
            )
            .show(ctx, |ui| {
                if self.background_blocked() || super::autoscroll::cancelling(ui.ctx()) { ui.disable(); }
                match state.view.as_str() {
                "chat" | "pins" | "search" | "history" => self.draw_chat(ui, state),
                "profile" => self.draw_profile(ui, state),
                "guild-settings" => self.draw_guild_settings(ui, state),
                "friends" | "requests" => self.draw_people(ui, state),
                _ => {
                    ui.vertical_centered(|ui| {
                        ui.add_space(80.);
                        self.logo(ui, 64.);
                        ui.heading("NotDiscord");
                        ui.label("Tus conversaciones, con una interfaz nativa.");
                        if ui.button("Iniciar sesión en Discord").clicked() {
                            self.simple("login");
                        }
                    });
                }
                }
            });
        let rail_rect = rail.response.rect;
        let navigation_rect = navigation.as_ref().map(|panel| panel.response.rect).unwrap_or(rail_rect);
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Middle,
            egui::Id::new("shell-dividers"),
        ));
        let stroke = egui::Stroke::new(1.0_f32, self.theme.line);
        let top = header.response.rect.top();
        let body_top = header.response.rect.bottom();
        let bottom = navigation_rect.bottom();
        let viewport = ctx.content_rect();
        let divider_edges = [top, body_top];
        for &y in &divider_edges[usize::from(desktop)..] {
            painter.line_segment(
                [
                    egui::pos2(header.response.rect.left(), y),
                    egui::pos2(viewport.right(), y),
                ],
                stroke,
            );
        }
        if nav_open {
            let split = navigation_rect.right();
            painter.line_segment([egui::pos2(split, if narrow && !desktop { body_top } else { top }), egui::pos2(split, bottom)], stroke);
        }
        painter.line_segment(
            [
                egui::pos2(rail_rect.right(), if narrow || desktop { top } else { body_top }),
                egui::pos2(rail.response.rect.right(), bottom),
            ],
            stroke,
        );
        if let Some(left) = members_left {
            painter.line_segment(
                [egui::pos2(left, body_top), egui::pos2(left, bottom)],
                stroke,
            );
        }
        self.draw_account(ctx, state, compact_account, compact_footer, layout);
        self.draw_error_notice(ctx, notice_top);
        #[cfg(test)]
        ctx.data_mut(|data| data.insert_temp(egui::Id::new("shell-layout"), (
            rail_rect, header.response.rect, navigation.as_ref().map(|panel| panel.response.rect), members_left,
        )));
    }

    fn desktop_caption(&self, ui: &mut egui::Ui, rect: egui::Rect, state: &AppSnapshot) {
        let viewport_center = ui.ctx().content_rect().center().x;
        let width = (2. * (rect.right() - viewport_center) - 16.).clamp(0., 360.);
        let context_rect = egui::Rect::from_center_size(
            egui::pos2(viewport_center, rect.center().y),
            egui::vec2(width, rect.height()),
        );
        let mut brand_rect = rect;
        brand_rect.max.x = context_rect.left().max(rect.left());
        fitted_text(ui, brand_rect, crate::brand::NAME, 12., self.theme.muted);
        let context = if state.selected_guild_id.is_empty() {
            "Inicio"
        } else {
            state.guilds.iter().find(|guild| guild.id == state.selected_guild_id)
                .map(|guild| guild.name.as_str()).unwrap_or("Servidor")
        };
        if width > 36. {
            let mut title = egui::text::LayoutJob::simple(
                context.split_whitespace().collect::<Vec<_>>().join(" "),
                theme::author_font_id(13.), self.theme.ink, width,
            );
            title.wrap.max_rows = 1;
            title.wrap.break_anywhere = true;
            let galley = ui.fonts_mut(|fonts| fonts.layout_job(title));
            ui.painter().with_clip_rect(ui.clip_rect().intersect(context_rect)).galley(
                context_rect.center() - galley.size() * 0.5, galley, self.theme.ink,
            );
        }
    }

    fn draw_desktop_navigation_header(&mut self, ui: &mut egui::Ui, state: &AppSnapshot, height: f32) {
        if state.selected_guild_id.is_empty() {
            self.draw_desktop_quick_search(ui, state, height);
            return;
        }
        let guild = state.guilds.iter().find(|guild| guild.id == state.selected_guild_id);
        let caption = guild.map(|item| item.name.as_str()).unwrap_or("Canales");
        let sense = if guild.is_some() { egui::Sense::click() } else { egui::Sense::hover() };
        let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), sense);
        let text_rect = if guild.is_some() {
            response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), caption));
            let arrow = egui::Rect::from_center_size(rect.right_center() - Vec2::new(17., 0.), Vec2::splat(28.));
            if response.hovered() {
                ui.painter().rect_filled(rect.shrink2(Vec2::new(0., 4.)), 7., self.theme.hover);
            }
            paint_icon(ui.painter(), arrow, Icon::Chevron, self.theme.muted, false);
            self.identity_focus(ui, &response);
            theme::highlighted_control_feedback(&response);
            rect.with_max_x(arrow.left())
        } else {
            rect
        };
        self.fitted_identity(ui, text_rect.with_min_x(rect.left() + 8.), caption, 15., self.theme.ink, None);
        ui.painter().line_segment([rect.left_bottom(), rect.right_bottom()], egui::Stroke::new(1_f32, self.theme.line));
        if let Some(guild) = guild {
            egui::Popup::menu(&response).show(|ui| self.nav_menu(ui, guild, state));
        }
    }

    fn open_conversation_menu(&mut self, ui: &mut egui::Ui) {
        if ui.button("Buscar entre mis amigos").clicked() {
            self.send("view", "friends", "", "", "");
            ui.close();
        }
        if ui.button("Añadir amigo").clicked() {
            self.prompt_add_friend();
            ui.close();
        }
    }

    fn draw_desktop_quick_search(&mut self, ui: &mut egui::Ui, state: &AppSnapshot, height: f32) {
        let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), egui::Sense::hover());
        let rect = row.shrink2(Vec2::new(0., 8.));
        let button = ui.interact(rect, ui.id().with("desktop-quick-search"), egui::Sense::click());
        let label = "Buscar conversación";
        button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), label));
        ui.painter().rect_filled(rect, 7., if button.hovered() { self.theme.hover } else { self.theme.input });
        let icon = egui::Rect::from_center_size(rect.left_center() + Vec2::new(17., 0.), Vec2::splat(28.));
        paint_icon(ui.painter(), icon, Icon::Search, self.theme.muted, false);
        fitted_text(ui, rect.with_min_x(icon.right() + 2.), label, 13., self.theme.muted);
        self.identity_focus(ui, &button);
        theme::highlighted_control_feedback(&button);
        ui.painter().line_segment([row.left_bottom(), row.right_bottom()], egui::Stroke::new(1_f32, self.theme.line));

        let query_id = button.id.with("query");
        let opened = button.clicked();
        if opened {
            ui.ctx().data_mut(|data| data.remove::<String>(query_id));
        }
        egui::Popup::menu(&button)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(232.);
                let mut query = ui.ctx().data(|data| data.get_temp::<String>(query_id)).unwrap_or_default();
                let input = ui.add_sized([ui.available_width(), 31.], bordered(
                    egui::TextEdit::singleline(&mut query)
                        .id(query_id).char_limit(128).hint_text("Nombre o grupo"),
                ).focus_id(query_id));
                if opened { input.request_focus(); }
                let needle = query.trim().trim_start_matches('@').to_lowercase();
                let press_enter = (input.has_focus() || input.lost_focus())
                    && ui.input(|input| input.key_pressed(egui::Key::Enter));
                let mut results = state.direct_messages.iter().filter(|item| {
                    !item.id.is_empty() && (needle.is_empty() || item.name.to_lowercase().contains(&needle))
                }).take(8).peekable();
                if results.peek().is_none() {
                    ui.label(RichText::new("No hay conversaciones que coincidan.").size(12.).color(self.theme.muted));
                }
                for (index, item) in results.enumerate() {
                    let row = self.navigation_button(
                        ui, if item.kind == "group" { Icon::Members } else { Icon::Chat },
                        &item.name, item.id == state.selected_channel_id, true,
                    );
                    if row.clicked() || press_enter && index == 0 {
                        self.navigate(item);
                        ui.close();
                        return;
                    }
                }
                ui.ctx().data_mut(|data| data.insert_temp(query_id, query));
                ui.separator();
                self.open_conversation_menu(ui);
            });
    }

    fn desktop_rail_indicator(
        &self, ui: &egui::Ui, rect: egui::Rect, selected: bool, hovered: bool, unread: bool,
    ) {
        let height = if selected { 28. } else if hovered { 16. } else if unread { 7. } else { return; };
        let marker = egui::Rect::from_center_size(rect.left_center() - Vec2::new(5., 0.), Vec2::new(4., height));
        let mut painter = ui.painter().clone();
        painter.set_clip_rect(ui.clip_rect().with_min_x(ui.clip_rect().left() - 8.));
        painter.rect_filled(marker, 2., if selected { self.theme.accent } else { self.theme.ink });
    }

    fn draw_error_notice(&mut self, ctx: &egui::Context, top: f32) {
        if self.error.is_empty() {
            return;
        }
        let margin = 12.;
        let width = (ctx.content_rect().width() - margin * 2.).clamp(1., 432.);
        egui::Area::new(egui::Id::new("shell-error-notice"))
            .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-margin, top - ctx.content_rect().top() + margin))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                if self.background_blocked() || super::autoscroll::cancelling(ui.ctx()) { ui.disable(); }
                egui::Frame::new()
                    .fill(self.theme.panel.to_opaque())
                    .stroke(egui::Stroke::new(1_f32, self.theme.line))
                    .corner_radius(10)
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(width - 22.);
                        ui.horizontal(|ui| {
                            let text_width = ui.available_width() - 32. - ui.spacing().item_spacing.x;
                            theme::vertical_scroll(ui).id_salt("shell-error-detail")
                                .max_height(116.).max_width(text_width).auto_shrink([false, true])
                                .show(ui, |ui| { ui.add(egui::Label::new(&self.error).wrap()); });
                            if icon_button_styled(ui, Icon::Close, 32., false, false, None, "Cerrar aviso").clicked() {
                                self.error.clear();
                            }
                        });
                    });
            });
    }
    fn navigation_button(
        &self, ui: &mut egui::Ui, icon: Icon, label: &str,
        selected: bool, compact: bool,
    ) -> egui::Response {
        let desktop = self.prefs.discord_layout;
        let height = if self.prefs.spacious { 42. } else if compact { 32. } else { 36. };
        let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, ui.is_enabled(), selected, label));
        if selected || response.hovered() {
            let fill = if selected { self.theme.selected } else { self.theme.hover };
            ui.painter().rect_filled(rect, 8., fill);
        }
        let icon_rect = egui::Rect::from_center_size(
            rect.left_center() + egui::vec2(if desktop { 19. } else { 22. }, 0.),
            Vec2::splat(if desktop { 30. } else { 34. }),
        );
        let ink = if desktop && !selected && !response.hovered() { self.theme.muted } else { self.theme.ink };
        paint_icon(ui.painter(), icon_rect, icon, ink, false);
        let text_rect = rect.with_min_x(rect.left() + if desktop { 39. } else { 48. });
        fitted_text(ui, text_rect, label, 14., ink);
        self.identity_focus(ui, &response);
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    fn prompt_add_friend(&mut self) {
        self.prompt_for(
            "Añadir amigo", "Nombre de usuario de Discord (sin @)", "add-friend", "", "", "", false,
        );
    }

    fn open_invitation(&mut self) {
        self.prompt_for(
            "Unirse con invitación",
            "Enlace o código de invitación",
            "invite-preview",
            "",
            "",
            "",
            false,
        );
    }

    fn logo(&mut self, ui: &mut egui::Ui, size: f32) -> egui::Response {
        if let Some(texture) = &self.logo_texture {
            return ui.add(
                egui::Image::new(texture)
                    .fit_to_exact_size(Vec2::splat(size))
                    .sense(egui::Sense::click()),
            );
        }
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click());
        let p = ui.painter();
        p.circle_filled(rect.center(), size * 0.48, self.theme.accent);
        let r = rect.shrink(size * 0.24);
        let pts = vec![
            egui::pos2(r.left(), r.bottom()),
            egui::pos2(r.left() + r.width() * 0.10, r.top() + r.height() * 0.18),
            egui::pos2(r.left() + r.width() * 0.30, r.top()),
            egui::pos2(r.left() + r.width() * 0.70, r.top()),
            egui::pos2(r.right() - r.width() * 0.10, r.top() + r.height() * 0.18),
            egui::pos2(r.right(), r.bottom()),
            egui::pos2(r.right() - r.width() * 0.25, r.bottom() + r.height() * 0.10),
            egui::pos2(r.left() + r.width() * 0.25, r.bottom() + r.height() * 0.10),
        ];
        p.add(egui::Shape::convex_polygon(
            pts,
            Color32::WHITE,
            egui::Stroke::NONE,
        ));
        p.circle_filled(
            egui::pos2(r.left() + r.width() * 0.30, r.center().y),
            size * 0.055,
            self.theme.accent,
        );
        p.circle_filled(
            egui::pos2(r.left() + r.width() * 0.70, r.center().y),
            size * 0.055,
            self.theme.accent,
        );
        response
    }
    fn rail_item(
        &mut self,
        ui: &mut egui::Ui,
        item: &NavItem,
        size: f32,
        selected: bool,
        call: bool,
        count: i32,
    ) -> egui::Response {
        let (rect, response) =
            ui.allocate_exact_size(egui::Vec2::splat(size + 8.), if item.kind=="guild" {egui::Sense::click_and_drag()}else{egui::Sense::click()});
        let hovered = ui.is_enabled() && ui.rect_contains_pointer(rect);
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, ui.is_enabled(), selected, &item.name));
        let desktop = self.prefs.discord_layout;
        if desktop {
            self.desktop_rail_indicator(ui, rect, selected, hovered, item.unread);
        }
        if selected || hovered {
            ui.painter().rect_filled(
                rect,
                if desktop { 15. } else { 26. },
                if hovered {
                    self.theme.hover
                } else {
                    self.theme.selected
                },
            );
        }
        if selected && !desktop {
            ui.painter().rect_filled(
                egui::Rect::from_min_size(
                    egui::pos2(rect.left() - 8., rect.top() + 8.),
                    egui::vec2(4., rect.height() - 16.),
                ),
                3.,
                self.theme.ink,
            );
        }
        let picture = rect.shrink(4.);
        let avatar = ui
            .scope_builder(
                egui::UiBuilder::new()
                    .max_rect(picture)
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| self.nav_avatar(ui, item, size),
            )
            .inner;
        if !desktop && item.unread && item.kind == "guild" {
            ui.painter().rect_stroke(
                picture,
                24.,
                egui::Stroke::new(2.0_f32, self.theme.accent),
                egui::StrokeKind::Inside,
            );
        }
        if count > 0 {
            let center = picture.right_bottom() - egui::vec2(3., 3.);
            let radius = if desktop { 8.5 } else { 10. };
            ui.painter().circle_filled(center, radius + 2., self.theme.rail);
            ui.painter().circle_filled(center, radius, Color32::from_rgb(218, 55, 66));
            ui.painter().text(
                center,
                egui::Align2::CENTER_CENTER,
                if count > 99 {
                    "99+".to_string()
                } else {
                    count.to_string()
                },
                egui::FontId::proportional(if desktop { 10. } else { 11. }),
                Color32::WHITE,
            );
        }
        if call {
            ui.painter().circle_filled(
                picture.right_top() + egui::vec2(-4., 4.),
                9.,
                presence_color("online"),
            );
        }
        self.identity_focus(ui, &response);
        response.union(avatar).on_hover_text(format!(
            "{}{}{}",
            item.name,
            if item.unread {
                " · mensajes sin leer"
            } else {
                ""
            },
            if call { " · llamada en curso" } else { "" }
        ))
    }
    fn draw_header(&mut self, ui: &mut egui::Ui, state: &AppSnapshot) {
        let available = ui.available_width();
        let show_search = !state.selected_channel_id.is_empty()
            && matches!(state.view.as_str(), "chat" | "pins" | "search" | "history");
        let guild_voice = !state.selected_guild_id.is_empty()
            && state.selected_channel_kind == "voice";
        let calls = (state.selected_guild_id.is_empty() || guild_voice)
            && !state.selected_channel_id.is_empty()
            && state.view == "chat";
        let pins = !state.selected_channel_id.is_empty() && matches!(state.view.as_str(), "chat" | "pins");
        let add = state.selected_channel_kind == "group" && state.view == "chat";
        let members = (state.selected_channel_kind == "dm"
            || state.selected_channel_kind == "group"
            || !state.selected_guild_id.is_empty() && state.channel_access.can_view_members)
            && state.view == "chat";
        let layout = ShellLayout::new(self.prefs.discord_layout);
        let narrow = ui.ctx().content_rect().width() < layout.narrow_at;
        let desktop = self.prefs.discord_layout;
        let size = if desktop || available < 360. { 32. } else { 36. };
        let inline_members = members && !narrow;
        let inline_pins = pins && !narrow && available >= if desktop { 440. } else { 512. };
        let inline_add = add && !narrow && available >= if desktop { 520. } else { 560. };
        let buttons = usize::from(calls) * if guild_voice { 1 } else { 2 }
            + usize::from(inline_members) + usize::from(inline_pins) + usize::from(inline_add);
        let gap = if desktop { 5. } else { 8. };
        let search_icon_only = narrow || (desktop && available < 494.);
        let search_width = if search_icon_only {
            size
        } else {
            (available - (buttons as f32 + 1.) * (size + gap) - 168.).clamp(136., 180.)
        };
        let add_friend = desktop && matches!(state.view.as_str(), "friends" | "requests");
        let actions_width = if show_search {
            buttons as f32 * (size + gap) + search_width + gap + size
        } else if add_friend {
            128.
        } else {
            0.
        };
        let (rect, _) = ui.allocate_exact_size(egui::vec2(available, if desktop { layout.header } else { 40. }), egui::Sense::hover());
        let actions_left = (rect.right() - actions_width).max(rect.left());
        let mut text_left = rect.left();
        let direct_message = (state.selected_guild_id.is_empty() && state.view == "chat")
            .then(|| state.direct_messages.iter().find(|item| item.id == state.selected_channel_id))
            .flatten();
        if actions_left - text_left >= 112. {
            if let Some(item) = direct_message {
                let side = if desktop { 26. } else { 32. };
                let picture = egui::Rect::from_min_size(
                    egui::pos2(text_left, rect.center().y - side / 2.), Vec2::splat(side),
                );
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(picture).layout(Layout::left_to_right(Align::Center)),
                    |ui| self.nav_avatar(ui, item, side),
                );
                text_left += side + if desktop { 8. } else { 12. };
            } else if desktop {
                let icon = match state.view.as_str() {
                    "friends" => Some(Icon::Members),
                    "requests" => Some(Icon::Mail),
                    "pins" => Some(Icon::Pin),
                    "search" => Some(Icon::Search),
                    "guild-settings" => Some(Icon::Settings),
                    "chat" if !state.selected_guild_id.is_empty() && !state.selected_channel_id.is_empty() =>
                        Some(if guild_voice { Icon::Speaker } else { Icon::Channel }),
                    _ => None,
                };
                if let Some(icon) = icon {
                    let target = egui::Rect::from_center_size(
                        egui::pos2(text_left + 14., rect.center().y), Vec2::splat(32.),
                    );
                    paint_icon(ui.painter(), target, icon, self.theme.muted, false);
                    text_left += 32.;
                }
            }
        }
        let heading = match state.view.as_str() {
            "friends" => "Amigos".to_string(),
            "requests" => "Solicitudes".to_string(),
            "profile" => "Perfil".to_string(),
            "guild-settings" => "Configuración del servidor".to_string(),
            "search" => "Resultados de búsqueda".to_string(),
            "pins" => "Mensajes fijados".to_string(),
            "history" => "Registro de esta sesión (RAM)".to_string(),
            _ if !desktop && !state.selected_guild_id.is_empty() && !state.selected_channel_id.is_empty() => {
                format!("# {}", state.channel_name)
            }
            _ => state.channel_name.clone(),
        };
        self.fitted_identity(
            ui,
            egui::Rect::from_min_max(
                egui::pos2(text_left, rect.top()),
                egui::pos2((actions_left - 12.).max(text_left), rect.bottom()),
            ),
            &heading,
            if desktop { 16. } else { 18. },
            self.theme.ink,
            direct_message.and_then(|item| item.recipient_server_tag.as_deref()),
        );
        if !show_search {
            if add_friend {
                let actions = rect.with_min_x(actions_left);
                ui.scope_builder(egui::UiBuilder::new().max_rect(actions).layout(Layout::right_to_left(Align::Center)), |ui| {
                    if ui.add_enabled(state.signed_in && !state.busy,
                        theme::primary(&self.theme, "Añadir amigo").min_size(Vec2::new(116., 30.))).clicked()
                    {
                        self.prompt_add_friend();
                    }
                });
            }
            self.search_open = false;
            self.search_focused = false;
            self.search_rect = egui::Rect::NOTHING;
            return;
        }

        let actions_rect =
            egui::Rect::from_min_max(egui::pos2(actions_left, rect.top()), rect.right_bottom());
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(actions_rect).layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = gap;
                let active = state.signed_in && !state.busy;
                if calls {
                    let in_selected_call = state.call_channel_id == state.selected_channel_id
                        && (state.voice_connected || state.voice_connecting);
                    let testing = mic_test_blocks_calls(ui.ctx());
                    let call_allowed = active && state.voice_available && !testing && (!guild_voice || !in_selected_call);
                    let uncertain = !guild_voice && state.call_discovery_uncertain;
                    let label = if testing {
                        "Detén la prueba del micrófono para conectar"
                    } else if guild_voice {
                        if in_selected_call && state.voice_connected { "Conectado a voz" }
                        else if in_selected_call { "Conectando a voz…" }
                        else if state.voice_connected || state.voice_connecting { "Cambiar a este canal de voz" }
                        else { "Conectar a voz" }
                    } else if uncertain {
                        "Iniciar llamada de voz. Estado de llamada sin confirmar"
                    } else {
                        "Iniciar llamada de voz"
                    };
                    let call = icon_button_styled(ui, Icon::Phone, size, !call_allowed, false, None, label);
                    if uncertain {
                        ui.painter().circle_filled(call.rect.right_top() + egui::vec2(-5., 5.), 2.5, self.theme.muted);
                    }
                    if call.clicked() {
                        self.send("voice", "", "", "", &state.selected_channel_id);
                    }
                    if !guild_voice
                        && icon_button_styled(ui, Icon::Video, size, !active || !state.voice_available || testing,
                            false, None, "Iniciar videollamada").clicked()
                    {
                        self.send("video-call", "", "", "", &state.selected_channel_id);
                    }
                }
                if inline_pins
                    && icon_button_styled(ui, Icon::Pin, size, !active, false, None, "Mensajes fijados").clicked()
                {
                    self.send("pins", "", "", "", &state.selected_channel_id);
                }
                if inline_add
                    && icon_button_styled(ui, Icon::AddMember, size, !active, false, None, "Añadir personas al grupo").clicked()
                {
                    self.prompt_group_member();
                }
                if !desktop {
                    self.draw_header_search(ui, state, size, search_width, search_icon_only);
                }
                if inline_members {
                    let visible = layout.inline_members(ui.ctx()) && self.sidebar_preference(state);
                    let dm = state.selected_channel_kind == "dm";
                    let label = if dm { "Perfil de la persona" } else { "Miembros" };
                    let button = icon_button_styled(
                        ui, if dm { Icon::Person } else { Icon::Members }, size, !active, false,
                        visible.then_some(self.theme.selected), label,
                    );
                    #[cfg(test)]
                    ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new("header-members-control"), button.rect));
                    if button.clicked() {
                        self.toggle_conversation_sidebar(ui.ctx(), state);
                    }
                }
                if desktop {
                    self.draw_header_search(ui, state, size, search_width, search_icon_only);
                }
                let more = icon_button_styled(ui, Icon::More, size, false, false, None, "Más acciones de la conversación");
                if desktop { super::chat::remember_menu_selection(&more, state); }
                egui::Popup::menu(&more).show(|ui| {
                    if pins && !inline_pins && ui.add_enabled(active, egui::Button::new("Mensajes fijados")).clicked() {
                        self.send("pins", "", "", "", &state.selected_channel_id);
                        ui.close();
                    }
                    if add && !inline_add && ui.add_enabled(active, egui::Button::new("Añadir personas al grupo")).clicked() {
                        self.prompt_group_member();
                        ui.close();
                    }
                    if members && !inline_members && ui.add_enabled(active, egui::Button::new(if state.selected_channel_kind == "dm" {
                        "Perfil de la persona"
                    } else {
                        "Miembros"
                    })).clicked() {
                        self.toggle_conversation_sidebar(ui.ctx(), state);
                        ui.close();
                    }
                    if desktop { self.history_menu(ui, state); }
                    else if ui.button("Registro de esta sesión (RAM)").clicked() {
                        self.send("history", "", "", "", &state.selected_channel_id);
                        ui.close();
                    }
                });
            },
        );
    }

    fn draw_header_search(
        &mut self, ui: &mut egui::Ui, state: &AppSnapshot, size: f32, width: f32, icon_only: bool,
    ) {
        if icon_only {
            let response = icon_button_styled(
                ui, Icon::Search, size, false, false,
                self.search_open.then_some(self.theme.selected), "Buscar mensajes",
            );
            self.search_rect = response.rect;
            if response.clicked() {
                self.search_open = !self.search_open;
            }
        } else {
            self.draw_message_search(ui, state, width);
        }
    }

    fn draw_message_search(&mut self, ui: &mut egui::Ui, state: &AppSnapshot, width: f32) {
        let search_ime = ui.is_enabled() && chat::composer_ime_active(ui.ctx());
        let height = if self.prefs.discord_layout { 30. } else { 36. };
        let padding = if self.prefs.discord_layout { 5 } else { 8 };
        let response = ui.add_sized(
            [width, height],
            bordered(
                egui::TextEdit::singleline(&mut self.search)
                    .id(egui::Id::new("message-search"))
                    .margin(egui::Margin { left: 36, right: 8, top: padding, bottom: padding })
                    .hint_text("Buscar mensajes"),
            ).focus_id(egui::Id::new("message-search")),
        );
        self.search_rect = response.rect;
        paint_icon(
            ui.painter(),
            egui::Rect::from_center_size(response.rect.left_center() + Vec2::new(19., 0.), Vec2::splat(30.)),
            Icon::Search,
            self.theme.muted,
            false,
        );
        if ui.is_enabled() {
            if response.has_focus() {
                let frame = ui.ctx().cumulative_frame_nr();
                ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new("search-header-input-frame"), frame));
            }
            let cursor = egui::TextEdit::load_state(ui.ctx(), response.id)
                .and_then(|state| state.cursor.char_range())
                .map(|range| range.primary.index)
                .unwrap_or_else(|| self.search.chars().count());
            if !search_ime && (response.has_focus() || response.clicked() || response.changed()) {
                self.search_open = true;
            }
            self.search_cursor = cursor;
            self.search_focused = response.has_focus();
            if !search_ime && (response.has_focus() || response.lost_focus())
                && ui.input(|input| input.key_pressed(egui::Key::Enter))
            {
                self.send("search", "", self.search.clone(), "", &state.selected_channel_id);
                self.search_open = false;
            }
        }
    }

    fn prompt_group_member(&mut self) {
        self.dialog_data = Value::Null;
        self.prompt_for(
            "Añadir persona al grupo", "Selecciona una amistad", "group-add", "", "", "", false,
        );
    }

    fn sidebar_preference(&self, state: &AppSnapshot) -> bool {
        if !state.selected_guild_id.is_empty() {
            self.prefs.show_server_members
        } else if state.selected_channel_kind == "dm" {
            self.prefs.show_dm_profile
        } else {
            self.prefs.show_group_members
        }
    }

    fn toggle_conversation_sidebar(&mut self, ctx: &egui::Context, state: &AppSnapshot) {
        let inline = ShellLayout::new(self.prefs.discord_layout).inline_members(ctx);
        let dm = state.selected_guild_id.is_empty() && state.selected_channel_kind == "dm";
        let group = state.selected_guild_id.is_empty() && !dm;
        if !inline {
            self.dialog = Some(if dm { Dialog::DmProfile } else { Dialog::Members });
        } else {
            let preference = if dm {
                &mut self.prefs.show_dm_profile
            } else if group {
                &mut self.prefs.show_group_members
            } else {
                &mut self.prefs.show_server_members
            };
            *preference = !*preference;
            if let Err(error) = self.prefs.save(&self.data_dir) {
                self.error = error;
            }
        }
        if group && (!inline || self.prefs.show_group_members) {
            self.simple("group-members");
        }
    }

    fn nav_row(&mut self, ui: &mut egui::Ui, item: &NavItem, state: &AppSnapshot) {
        self.emoji_section(ui, ("navigation-row-emojis", &item.id), |this, ui| this.nav_row_inner(ui, item, state));
    }
    fn nav_row_inner(&mut self, ui: &mut egui::Ui, item: &NavItem, state: &AppSnapshot) {
        let desktop = self.prefs.discord_layout;
        let (_, height) = nav_metrics(item, self.prefs.compact, self.prefs.spacious, desktop);
        if matches!(item.kind.as_str(), "category" | "section") {
            let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height),
                if item.kind == "category" { egui::Sense::click() } else { egui::Sense::hover() });
            let response=if item.kind=="category" {response.on_hover_cursor(egui::CursorIcon::PointingHand)} else {response};
            if item.kind == "category" {
                response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), &item.name));
                if response.clicked() {
                    ui.ctx().data_mut(|data| {
                        let values = Arc::make_mut(data.get_temp_mut_or_default::<Arc<HashSet<String>>>(category_key(state)));
                        if !values.remove(&item.id) && values.len() < 2000 { values.insert(item.id.clone()); }
                    });
                    ui.ctx().request_repaint();
                }
            }
            let collapsed = collapsed_categories(ui.ctx(), state).is_some_and(|values| values.contains(&item.id));
            if desktop {
                let expandable = item.kind == "category";
                let ink = if response.hovered() { self.theme.ink } else { self.theme.muted };
                if expandable {
                    let glyph = egui::Rect::from_center_size(rect.left_center() + Vec2::new(11., 0.), Vec2::splat(24.));
                    paint_icon(ui.painter(), glyph, Icon::Chevron, ink, collapsed);
                    self.identity_focus(ui, &response);
                }
                self.identity_with_font(
                    ui, rect.with_min_x(rect.left() + if expandable { 24. } else { 8. }),
                    &item.name.to_uppercase(), theme::author_font_id(11.), ink, None,
                );
                return;
            }
            let label = format!(
                "{}{}",
                if item.kind == "category" { if collapsed { "▸ " } else { "▾ " } } else { "" },
                item.name
            );
            fitted_text(
                ui,
                egui::Rect::from_min_max(
                    rect.left_top() + egui::vec2(5., 10.),
                    rect.right_bottom(),
                ),
                &label,
                12.,
                self.theme.muted,
            );
            return;
        }
        let private = matches!(item.kind.as_str(), "dm" | "group");
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), height),
            egui::Sense::click(),
        );
        let response=response.on_hover_cursor(egui::CursorIcon::PointingHand);
        let selected = item.id == state.selected_channel_id;
        let hovered = ui.is_enabled() && ui.rect_contains_pointer(rect);
        let highlighted = hovered || response.has_focus();
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, ui.is_enabled(), selected, &item.name));
        if selected || highlighted {
            let surface = if selected { self.theme.selected } else { self.theme.hover };
            let nameplate = if highlighted && self.prefs.highlight_profiles { item.recipient_nameplate } else { None };
            ui.painter().add(self.identity_highlight(rect, surface, nameplate));
        }
        if selected && !desktop {
            ui.painter().rect_filled(
                egui::Rect::from_min_max(rect.left_top() + egui::vec2(0., 6.), rect.left_bottom() + egui::vec2(3., -6.)),
                2., self.theme.accent,
            );
        }
        self.identity_focus(ui, &response);
        let mut left = rect.left() + if desktop { 8. } else { 12. };
        let mut right = rect.right() - 8.;
        let mut close_control = None;
        if private {
            let close_rect = egui::Rect::from_center_size(
                egui::pos2(right - 12., rect.center().y), Vec2::splat(28.),
            );
            let close = ui.interact(close_rect, response.id.with("close"), egui::Sense::click());
            close.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "Cerrar conversación"));
            if highlighted || close.has_focus() {
                paint_icon(ui.painter(), close_rect, Icon::Close, self.theme.muted, false);
                self.identity_focus(ui, &close);
            }
            let close = close.on_hover_text("Cerrar conversación");
            if close.clicked() {
                self.send("close-dm", &item.id, "", "", "");
                return;
            }
            close_control = Some(close);
            right = close_rect.left() - 4.;
        }
        let mut voice_join = None;
        if item.kind == "voice" {
            let connected = state.call_channel_id == item.id && state.voice_connected;
            let busy = (state.call_channel_id == item.id && (state.voice_connecting || state.voice_connected))
                || mic_test_blocks_calls(ui.ctx());
            let button_rect = egui::Rect::from_center_size(
                egui::pos2(right - 14., rect.center().y), egui::vec2(28., 28.));
            let join = ui.scope_builder(egui::UiBuilder::new().max_rect(button_rect), |ui| {
                ui.add_enabled_ui(state.signed_in && state.voice_available && !busy, |ui| icon_button(ui, Icon::Phone, 28., false, false)).inner
            }).inner;
            join.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, state.signed_in&&state.voice_available&&!busy,
                if connected { "Conectado a voz" } else { "Conectar al audio del canal" }));
            let clicked = join.clicked() && state.signed_in && state.voice_available && !busy;
            join.on_hover_text(if connected {"Ya estás conectado. Selecciona el nombre para abrir el chat."}
                else if busy {"La conexión ya está en curso o la prueba del micrófono está activa."}
                else if state.voice_connected || state.voice_connecting {"Cambiar el audio a este canal."}
                else {"Conectar al audio de este canal. El nombre abre solamente su chat."});
            #[cfg(test)] ui.ctx().data_mut(|data|data.insert_temp(egui::Id::new(("guild-voice-join",&item.id)),button_rect));
            voice_join = Some((button_rect, clicked));
            right -= 34.;
        }
        let mut avatar = None;
        if private {
            let size = if desktop {
                if self.prefs.compact { 28. } else { 32. }
            } else if self.prefs.compact {
                34.
            } else {
                40.
            };
            let picture = egui::Rect::from_center_size(
                egui::pos2(left + size / 2., rect.center().y),
                egui::Vec2::splat(size),
            );
            avatar = Some(
                ui.scope_builder(
                    egui::UiBuilder::new()
                        .max_rect(picture)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| self.nav_avatar(ui, item, size),
                )
                .inner,
            );
            if !item.presence.is_empty() {
                let center = picture.right_bottom() - egui::vec2(4., 4.);
                ui.painter().circle_filled(center, 7., self.theme.panel);
                ui.painter()
                    .circle_filled(center, 5., presence_color(&item.presence));
            }
            left += size + if desktop { 8. } else { 12. };
        } else {
            let symbol = egui::Rect::from_center_size(
                egui::pos2(left + 10., rect.center().y),
                egui::vec2(22., 22.),
            );
            let voice = matches!(item.kind.as_str(), "voice" | "stage");
            if desktop {
                let ink = if selected || item.unread { self.theme.ink } else { self.theme.muted };
                paint_icon(ui.painter(), symbol.expand(4.), if voice { Icon::Speaker } else { Icon::Channel }, ink, false);
            } else {
                fitted_text(ui, symbol, if voice { "◉" } else { "#" }, 20., self.theme.muted);
            }
            left += if desktop { 25. } else { 30. };
        }
        if item.mention_count > 0 {
            let label = if item.mention_count > 99 {
                "99+".to_string()
            } else {
                item.mention_count.to_string()
            };
            let width = if item.mention_count > 99 { 27. } else { 21. };
            let badge = egui::Rect::from_center_size(
                egui::pos2(right - width / 2., rect.center().y),
                egui::vec2(width, 19.),
            );
            ui.painter()
                .rect_filled(badge, 9., if desktop { Color32::from_rgb(204, 63, 77) } else { self.theme.accent_surface });
            ui.painter().text(
                badge.center(),
                egui::Align2::CENTER_CENTER,
                label,
                egui::FontId::proportional(11.),
                Color32::WHITE,
            );
            right -= width + 5.;
        } else if item.unread {
            if desktop && !private {
                ui.painter().circle_filled(rect.left_center() + Vec2::new(3., 0.), 2.5, self.theme.ink);
            } else {
                ui.painter().circle_filled(egui::pos2(right - 4., rect.center().y), 3.5, self.theme.ink);
                right -= 12.;
            }
        }
        if private && item.is_pinned {
            let pin = egui::Rect::from_center_size(
                egui::pos2(right - 7.5, rect.center().y),
                egui::vec2(15., 15.),
            );
            super::icons::paint_pin(ui.painter(), pin, self.theme.muted);
            right -= 20.;
        }
        let text_color = if item.is_muted || item.notifications_disabled {
            self.theme.muted
        } else if item.kind == "voice" && item.id == state.call_channel_id && state.voice_connected {
            Color32::from_rgb(35, 165, 90)
        } else if desktop && !item.unread && !selected && !highlighted {
            self.theme.muted
        } else {
            self.theme.ink
        };
        let width = (right - left).max(0.);
        // Read state owns the weight. Selection, pins and hover have their own indicators.
        let name_size = if desktop { 14. } else { 16. };
        let name_font = if item.unread { theme::author_font_id(name_size) }
            else { egui::FontId::proportional(name_size) };
        if private {
            let fallback = if !item.subtitle.is_empty() {
                item.subtitle.as_str()
            } else if !item.presence.is_empty() {
                presence_label(&item.presence)
            } else {
                ""
            };
            let secondary = nav_secondary(item);
            let text_height = 20.
                + if secondary { 18. } else { 0. }
                + if item.has_active_call { 16. } else { 0. };
            let mut top = rect.center().y - text_height / 2.;
            let name_rect = egui::Rect::from_min_size(egui::pos2(left, top), egui::vec2(width, 20.));
            let name_rect = if item.kind == "dm" {
                friend_voice_badge(ui, name_rect, state, &item.recipient_id)
            } else { name_rect };
            self.identity_with_font(ui, name_rect, &item.name, name_font, text_color, item.recipient_server_tag.as_deref());
            theme::highlighted_control_feedback(&response);
            top += 20.;
            if item.has_active_call {
                let call_rect = egui::Rect::from_min_size(
                    egui::pos2(left, top + 1.), egui::vec2(13., 13.),
                );
                super::icons::paint_call(ui.painter(), call_rect, self.theme.accent);
                fitted_text(
                    ui,
                    egui::Rect::from_min_size(egui::pos2(left + 17., top), egui::vec2((width - 17.).max(0.), 16.)),
                    if item.incoming_call_ringing {
                        "Llamada entrante"
                    } else {
                        "Llamada en curso"
                    },
                    12.,
                    self.theme.accent,
                );
                top += 16.;
            }
            if secondary {
                self.presence_line(
                    ui,
                    egui::Rect::from_min_size(egui::pos2(left, top), egui::vec2(width, 18.)),
                    &item.custom_status,
                    item.custom_status_emoji.as_ref(),
                    &item.activities,
                    &item.activity_text,
                    fallback,
                );
            }
        } else {
            let name_rect = egui::Rect::from_min_max(
                egui::pos2(left, rect.top()),
                egui::pos2(right.max(left), rect.bottom()),
            );
            self.identity_with_font(ui, name_rect, &item.name, name_font, text_color, None);
            theme::highlighted_control_feedback(&response);
        }
        if voice_join.as_ref().is_some_and(|(_,clicked)|*clicked) {
            self.navigate(item);
            self.send("voice", &item.id, "", "", &item.id);
        } else if response.clicked() || avatar.as_ref().is_some_and(egui::Response::clicked)
        {
            self.navigate(item);
        }
        let mut menu_response = avatar.map_or_else(|| response.clone(), |avatar| response.union(avatar));
        if let Some(close) = close_control {
            menu_response = menu_response.union(close);
        }
        self.nav_context_menu(&menu_response, item, state);
        ui.advance_cursor_after_rect(rect);
    }
    fn nav_context_menu(&mut self,response:&egui::Response,item:&NavItem,state:&AppSnapshot) {
        let target=super::menus::bind(response,super::menus::Target::Navigation(item.clone()),state);
        response.context_menu(|ui|if let super::menus::Target::Navigation(item)=target {self.nav_menu(ui,&item,state)});
    }
    fn nav_menu(&mut self, ui: &mut egui::Ui, item: &NavItem, state: &AppSnapshot) {
        let mut sections=super::menus::Sections::new();
        sections.section(ui,true);
        if item.kind == "guild" {
            if ui.button("Abrir servidor").clicked() {
                self.send("guild", &item.id, "", "", "");
                ui.close();
            }
            if ui.button("Marcar como leído").clicked() {
                self.send("guild-mark-read", &item.id, "", "", "");
                ui.close();
            }
            sections.section(ui,true);
            if ui
                .button(if item.is_muted {
                    "Reactivar notificaciones"
                } else {
                    "Silenciar servidor"
                })
                .clicked()
            {
                self.send("guild-mute", &item.id, "", "", "");
                ui.close();
            }
            super::menus::submenu(ui,"Ajustes de notificaciones",|ui|self.guild_notification_options(ui,item,state));
            let mut hidden = item.guild_notifications.hide_muted_channels;
            if super::menus::toggle(ui,&mut hidden,"Ocultar canales silenciados").on_hover_text("Preferencia local de este servidor. El canal abierto permanece visible.").changed() {
                self.send("guild-hide-muted",&item.id,hidden.to_string(),"","");
                ui.close();
            }
            if item.can_invite && ui.button("Invitar a personas").clicked() {
                self.send("guild-invite", &item.id, "", "", "");
                ui.close();
            }
            sections.section(ui,true);
            if ui.button("Configuración del servidor").clicked() {
                self.send("guild-settings", &item.id, "", "", "");
                ui.close();
            }
            if ui
                .button(RichText::new("Salir del servidor").color(Color32::from_rgb(242, 63, 67)))
                .clicked()
            {
                self.confirm(
                    "Salir del servidor",
                    "¿Salir de este servidor? Para volver necesitarás otra invitación.",
                    UiAction::id("guild-leave", &item.id),
                );
                ui.close();
            }
            sections.section(ui,true);
            if ui.button("Copiar ID del servidor").clicked() {
                ui.ctx().copy_text(item.id.clone());
                ui.close();
            }
            return;
        }
        let private = matches!(item.kind.as_str(), "dm" | "group");
        if ui
            .button(if private {
                "Abrir conversación"
            } else {
                "Abrir canal"
            })
            .clicked()
        {
            self.navigate(item);
            ui.close();
        }
        if private
            && ui
                .button(if item.is_pinned {
                    "Desfijar conversación"
                } else {
                    "Fijar conversación"
                })
                .clicked()
        {
            self.send("pin-dm", &item.id, "", "", "");
            ui.close();
        }
        if ui.button("Marcar como leído").clicked() {
            self.send("mark-read", &item.id, "", "", "");
            ui.close();
        }
        if private && ui.button("Cerrar conversación").clicked() {
            self.send("close-dm", &item.id, "", "", "");
            ui.close();
        }
        if private {
            sections.section(ui,true);
            if !item.recipient_id.is_empty() && ui.button("Ver perfil").clicked() {
                self.send(
                    "profile",
                    &item.recipient_id,
                    "",
                    "",
                    &state.selected_channel_id,
                );
                ui.close();
            }
            if ui
                .add_enabled(state.voice_available, egui::Button::new("Llamar"))
                .clicked()
            {
                self.send("call-dm", &item.id, "", "", &item.id);
                ui.close();
            }
        }
        sections.section(ui,true);
        if ui
            .button(if item.is_muted {
                "Reactivar notificaciones"
            } else {
                "Desactivar notificaciones"
            })
            .clicked()
        {
            self.send(
                "mute-channel",
                &item.id,
                (!item.is_muted).to_string(),
                "",
                "",
            );
            ui.close();
        }
        if private && !item.recipient_id.is_empty() {
            sections.section(ui,true);
            if ui
                .button(RichText::new("Bloquear").color(Color32::from_rgb(242, 63, 67)))
                .clicked()
            {
                self.confirm(
                    "Bloquear usuario",
                    "¿Bloquear a esta persona?",
                    UiAction::id("block-user", &item.recipient_id),
                );
                ui.close();
            }
            if state
                .relationships
                .iter()
                .any(|relation| relation.kind == 1 && relation.user.id == item.recipient_id)
                && ui
                    .button(RichText::new("Quitar amistad").color(Color32::from_rgb(242, 63, 67)))
                    .clicked()
            {
                self.confirm(
                    "Quitar amistad",
                    "¿Quitar esta persona de tus amigos?",
                    UiAction::id("remove-friend", &item.recipient_id),
                );
                ui.close();
            }
        }
        sections.section(ui,true);
        if ui.button("Copiar ID").clicked() {
            ui.ctx().copy_text(item.id.clone());
            ui.close();
        }
    }
    pub(super) fn guild_notification_options(&mut self, ui: &mut egui::Ui, item: &NavItem, state: &AppSnapshot) {
        let settings = &item.guild_notifications;
        ui.add_enabled_ui(state.signed_in && !settings.pending && state.network_safety==notdiscord_core::safety::SafetyState::Allowed, |ui| {
            for (mode,label) in [(0,"Todos los mensajes"),(1,"Solo @menciones"),(2,"Nada")] {
                if ui.radio(settings.message_notifications==Some(mode),label).clicked() {
                    self.send("guild-notifications",&item.id,serde_json::json!({"message_notifications":mode}).to_string(),"","");
                    ui.close();
                }
            }
            if settings.message_notifications.is_none() { ui.small("Modo actual sin confirmar."); }
            ui.separator();
            for (key,label,flag,known) in [
                ("suppress_everyone","Suprimir @everyone y @here",settings.suppress_everyone,settings.suppress_everyone_known),
                ("suppress_roles","Suprimir menciones de roles",settings.suppress_roles,settings.suppress_roles_known),
            ] {
                let mut value = flag;
                if ui.add(egui::Checkbox::new(&mut value,label).indeterminate(!known)).changed() {
                    self.send("guild-notifications",&item.id,serde_json::json!({key:value}).to_string(),"","");
                    ui.close();
                }
            }
        });
        if settings.pending { ui.horizontal(|ui| {ui.spinner();ui.label("Guardando…");}); }
    }
    fn draw_account(
        &mut self, ctx: &egui::Context, state: &AppSnapshot,
        rail_only: bool, compact: bool, layout: ShellLayout,
    ) {
        let inset = layout.account_inset;
        let blocked = self.background_blocked() || super::autoscroll::cancelling(ctx);
        let footer = egui::Area::new(egui::Id::new("account-panel"))
            .anchor(egui::Align2::LEFT_BOTTOM, Vec2::new(inset, -inset))
            .order(egui::Order::Foreground)
            .interactable(!blocked)
            .show(ctx, |ui| {
                if blocked { ui.disable(); }
                egui::Frame::new()
                    .fill(self.theme.header)
                    .corner_radius(if self.prefs.discord_layout { 10 } else { 0 })
                    .inner_margin(egui::Margin::symmetric(layout.account_margin, 0))
                    .show(ui, |ui| {
                        let outer_width = layout.rail + if rail_only { 0. } else { layout.navigation };
                        ui.set_width(outer_width - 2. * (f32::from(layout.account_margin) + inset));
                        ui.spacing_mut().item_spacing.y = 0.;
                        if rail_only {
                            ui.separator();
                            ui.allocate_ui_with_layout(
                                egui::vec2(ui.available_width(), layout.account - 1.),
                                Layout::left_to_right(Align::Center),
                                |ui| {
                                    self.account_avatar(ui, state);
                                },
                            );
                            return;
                        }
                        if !state.voice_error.is_empty() {
                            ui.horizontal(|ui| {
                                ui.colored_label(Color32::from_rgb(242, 63, 67), "Error de conexión de voz");
                                if ui.small_button("Cerrar aviso").clicked() { self.simple("dismiss-voice-error"); }
                            });
                            theme::vertical_scroll(ui).id_salt("voice-error-detail")
                                .max_height(if compact { 40. } else { 76. })
                                .auto_shrink([false, true]).show(ui, |ui| {
                                    ui.add(egui::Label::new(&state.voice_error).wrap());
                                });
                            ui.separator();
                        }
                        if let Some(game) = own_game(state) {
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), if compact { 22. } else { 44. }), egui::Sense::hover());
                            paint_activity(ui, egui::Rect::from_min_size(rect.min + egui::vec2(2., 2.), egui::vec2(18., 18.)), false);
                            let text = egui::Rect::from_min_max(rect.min + egui::vec2(28., 0.), rect.max);
                            if compact { fitted_text(ui, text, &format!("Jugando a {game}"), 12., self.theme.ink); }
                            else {
                                fitted_text(ui, egui::Rect::from_min_size(text.min, egui::vec2(text.width(), 18.)), "ACTIVIDAD DE JUEGO", 11., self.theme.muted);
                                fitted_text(ui, egui::Rect::from_min_max(text.min + egui::vec2(0., 20.), text.max), game, 14., self.theme.ink);
                            }
                            ui.separator();
                        }
                        if state.voice_rejoin != VoiceRejoinState::Inactive {
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(),44.), egui::Sense::hover());
                            let text = egui::Rect::from_min_max(rect.min, rect.max - egui::vec2(32., 0.));
                            let status = match state.voice_rejoin {
                                VoiceRejoinState::Closing => "Cerrando el motor de voz…",
                                VoiceRejoinState::Leaving => "Esperando la salida de Discord…",
                                VoiceRejoinState::WaitingForGateway => "Esperando conexión con Discord…",
                                VoiceRejoinState::Cooldown => "Esperando el plazo de voz…",
                                VoiceRejoinState::Ready | VoiceRejoinState::Inactive => "Recuperación de voz detenida",
                            };
                            fitted_text(ui, egui::Rect::from_min_size(text.min, egui::vec2(text.width(), 20.)), status, 12., self.theme.accent);
                            fitted_text(ui, egui::Rect::from_min_max(text.min + egui::vec2(0., 22.), text.max), &state.call_channel_name, 12., self.theme.muted);
                            let button = egui::Rect::from_center_size(egui::pos2(rect.right() - 13., rect.top() + 13.), egui::vec2(26., 26.));
                            let leave = ui.scope_builder(egui::UiBuilder::new().max_rect(button), |ui| icon_button(ui, Icon::Phone, 26., false, true)).inner.on_hover_text("Salir de la llamada");
                            leave.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Salir de la llamada"));
                            if leave.clicked() { self.simple("disconnect-voice"); }
                            ui.advance_cursor_after_rect(rect.union(button));
                            let enabled = state.voice_rejoin == VoiceRejoinState::Ready;
                            let retry = ui.add_enabled(enabled, egui::Button::new("Reconectar voz"));
                            let detail = if state.voice_error.is_empty() { status } else { state.voice_error.as_str() };
                            let retry = if enabled { retry.on_hover_text(detail) } else { retry.on_disabled_hover_text(detail) };
                            if retry.clicked() {
                                self.send("retry-voice", &state.call_channel_id, "",
                                    state.call_instance_id.to_string(), &state.notification_generation.to_string());
                            }
                            ui.separator();
                        }
                        if !state.signed_in && ui.button("Iniciar sesión").clicked() {
                            self.simple("login");
                        }
                        if connection_notice_visible(state) { self.draw_connection_notice(ui, state, compact); }
                        if self.updater.control_visible() {
                            ui.separator();
                            self.updater.button(ui, update_would_interrupt_call(state), self.theme.accent_surface);
                        }
                        if state.voice_rejoin == VoiceRejoinState::Inactive && (state.voice_connected || state.voice_connecting) {
                            self.draw_active_voice_footer(ui, state, layout);
                        }
                        ui.separator();
                        ui.allocate_ui_with_layout(
                            egui::vec2(ui.available_width(), layout.account - 1.),
                            Layout::left_to_right(Align::Center),
                            |ui| self.account_controls(ui, state),
                        );
                    });
            });
        #[cfg(test)] ctx.data_mut(|data| data.insert_temp(egui::Id::new("left-footer-rect"), footer.response.rect));
        #[cfg(not(test))] let _ = footer;
    }
    fn account_avatar(&mut self, ui: &mut egui::Ui, state: &AppSnapshot) -> egui::Response {
        let user = state.current_user.clone().unwrap_or_default();
        let display_presence = self.visual_presence(state);
        let voice_ring = ui.painter().add(egui::Shape::Noop);
        let size = if self.prefs.discord_layout { 32. } else { 40. };
        let avatar = self.avatar(ui, &user, &display_presence, size);
        if super::voice::self_speaking(state) {
            ui.painter().set(voice_ring, super::voice::speaking_ring(avatar.rect));
        }
        self.identity_focus(ui, &avatar);
        avatar.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), "Menú de cuenta"));
        #[cfg(test)]
        ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new("account-avatar"), avatar.rect));
        if avatar.secondary_clicked() {
            super::menus::requested(ui.ctx(), egui::Popup::default_response_id(&avatar));
        }
        avatar.context_menu(|ui| self.account_menu(ui, state));
        egui::Popup::menu(&avatar)
            .id(avatar.id.with("account-left-menu"))
            .show(|ui| self.account_menu(ui, state));
        avatar
    }

    fn account_controls(&mut self, ui: &mut egui::Ui, state: &AppSnapshot) {
        ui.spacing_mut().item_spacing.x = 4.;
        self.account_avatar(ui, state);
        ui.add_space(4.);
        let user = state.current_user.as_ref();
        let name_text = user.map(|user| {
            if user.display_name.is_empty() { user.name.as_str() } else { user.display_name.as_str() }
        }).filter(|name| !name.is_empty()).unwrap_or("Sin sesión");
        let desktop = self.prefs.discord_layout;
        let name_height = if desktop { 36. } else { 40. };
        let controls_width = 4. * 32. + 2. * 20. + 6. * ui.spacing().item_spacing.x;
        let name_width = ui.available_width() - controls_width;
        if name_width >= 20. {
            let (name_rect, name) = ui.allocate_exact_size(Vec2::new(name_width, name_height), egui::Sense::click());
            name.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), name_text));
            if name.hovered() || name.has_focus() {
                ui.painter().rect_filled(name_rect.expand2(Vec2::new(3., 0.)), 8., self.theme.hover);
            }
            self.identity_focus(ui, &name);
            let status = if state.signed_in { self.visual_presence(state) } else { String::new() };
            let top_line = if status.is_empty() && desktop { name_height } else if desktop { 19. } else { 22. };
            self.fitted_identity(ui, egui::Rect::from_min_size(name_rect.min, Vec2::new(name_rect.width(), top_line)),
                name_text, if desktop { 14. } else { 15. }, self.theme.ink, None);
            if !status.is_empty() {
                fitted_text(ui, name_rect.with_min_y(name_rect.top() + top_line), presence_label(&status), 12., self.theme.muted);
            }
            egui::Popup::menu(&name).show(|ui| self.account_menu(ui, state));
        }
        self.account_audio_action(ui, state, super::voice::MediaTarget::Input);
        self.account_audio_action(ui, state, super::voice::MediaTarget::Output);
        self.account_action(ui, Icon::Activity, state.game_activity_available, !state.game_activity_enabled,
            "Mostrar actividad en Discord", "toggle-game-activity");
        let settings = icon_button_styled(ui, Icon::Settings, 32., false, false, None, "Ajustes");
        #[cfg(test)] ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new("account-settings-button"), settings.rect));
        if settings.clicked() {
            self.open_account_settings();
        }
    }

    fn account_audio_action(&mut self, ui: &mut egui::Ui, state: &AppSnapshot, target: super::voice::MediaTarget) {
        let (icon, off, label, action, options_label) = if target == super::voice::MediaTarget::Input {
            (Icon::Mic, state.self_mute || state.self_deaf,
             if state.self_mute || state.self_deaf { "Activar micrófono" } else { "Silenciar micrófono" },
             "toggle-mute", "Ajustes del micrófono")
        } else {
            (Icon::Headphones, state.self_deaf, if state.self_deaf { "Reactivar audio" } else { "Ensordecer" },
             "toggle-deafen", "Ajustes de salida de audio")
        };
        let toggle = icon_button_styled(ui, icon, 32., !state.signed_in, off, None, label);
        let options = icon_button_styled(ui, Icon::Chevron, 20., false, false, None, options_label);
        #[cfg(test)] ui.ctx().data_mut(|data| data.insert_temp(egui::Id::new(("account-audio-buttons", action)), [toggle.rect, options.rect]));
        if toggle.clicked() { self.simple(action); }
        if toggle.secondary_clicked() || options.clicked() { self.open_media(target); }
    }

    fn account_action(
        &mut self, ui: &mut egui::Ui, icon: Icon, enabled: bool, off: bool, label: &str, action: &str,
    ) {
        if icon_button_styled(ui, icon, 32., !enabled, off, None, label).clicked() {
            self.simple(action);
        }
    }

    fn open_account_settings(&mut self) {
        self.settings_backup = Some(self.prefs.clone());
        self.dialog = Some(Dialog::Settings);
    }

    fn draw_active_voice_footer(&mut self, ui: &mut egui::Ui, state: &AppSnapshot, layout: ShellLayout) {
        let (content, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), layout.call), egui::Sense::hover());
        let desktop = self.prefs.discord_layout;
        let rect = if desktop { content }
            else { content.expand2(egui::vec2(f32::from(layout.account_margin), 0.)) };
        ui.painter().rect_filled(rect, if desktop { 8. } else { 0. }, self.theme.panel);
        if !desktop {
            ui.painter().line_segment([rect.left_top(), rect.right_top()], egui::Stroke::new(1_f32, self.theme.line));
        }
        let mut strip = ui.new_child(egui::UiBuilder::new().id_salt("active-call-strip")
            .max_rect(content.shrink2(egui::vec2(if desktop { 8. } else { 0. }, 5.))).layout(Layout::top_down(Align::Min)));
        strip.set_clip_rect(ui.clip_rect().intersect(content));
        strip.spacing_mut().item_spacing = egui::vec2(8., 4.);
        let ui = &mut strip;
        let status = if state.voice_connected {
            "En llamada"
        } else if state.call_status_label.is_empty() {
            "Conectando a voz…"
        } else {
            &state.call_status_label
        };
        let status_color = if !state.voice_connected {
            self.theme.accent
        } else if ui.visuals().dark_mode {
            Color32::from_rgb(119, 221, 174)
        } else {
            Color32::from_rgb(18, 99, 68)
        };
        let return_to_call = !state.call_channel_id.is_empty()
            && (state.view != "chat" || state.selected_channel_id != state.call_channel_id
                || !super::voice::call_panel_visible(state));
        ui.horizontal(|ui| {
            let right = if return_to_call { 68. } else { 0. };
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width() - right, if desktop { 20. } else { 24. }), egui::Sense::hover());
            self.fitted_identity(ui, rect, status, 14., status_color, None);
            if return_to_call && ui.add(egui::Link::new(RichText::new("Volver ↗").size(14.)))
                .on_hover_text("Volver a la llamada").clicked()
            {
                self.send("return-active-call", &state.call_channel_id, "",
                    state.call_instance_id.to_string(), &state.notification_generation.to_string());
            }
        });
        let destination = state.guilds.iter().find(|guild| guild.id == state.call_guild_id)
            .map(|guild| format!("{} / {}", guild.name, state.call_channel_name))
            .unwrap_or_else(|| state.call_channel_name.clone());
        let count = state.call_participants.len();
        let detail = format!("{destination} · {count} {}", if count == 1 { "participante" } else { "participantes" });
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 18.), egui::Sense::hover());
        fitted_text(ui, rect, &detail, 12., self.theme.muted);
        let [_, _, screen, camera, sounds, hang_up] = super::voice::call_controls(ui, state, mic_test_blocks_calls(ui.ctx()));
        self.draw_call_controls(ui, state, &[camera, screen, sounds, hang_up], if desktop { 34. } else { 44. });
    }

    fn draw_connection_notice(&mut self, ui: &mut egui::Ui, state: &AppSnapshot, compact: bool) {
        use notdiscord_core::models::ConnectionPhase;
        let remaining = state.connection_retry_at.map_or(0, |at| {
            (at.signed_duration_since(chrono::Utc::now()).num_milliseconds().max(0) + 999) / 1000
        });
        if state.connection_phase == ConnectionPhase::Cooldown && remaining > 0 {
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        }
        let detail = match state.connection_phase {
            ConnectionPhase::Recovering => "Conectando…".to_owned(),
            ConnectionPhase::Cooldown if remaining > 0 => format!("Espera {remaining} s"),
            ConnectionPhase::Cooldown if state.connection_retry_at.is_none() => "Esperando el cierre del intento anterior".to_owned(),
            ConnectionPhase::Cooldown => "Preparando reintento…".to_owned(),
            _ => "Detenido hasta que lo pidas".to_owned(),
        };
        ui.separator();
        if !compact { ui.colored_label(Color32::from_rgb(242, 63, 67), "Sin conexión con Discord"); }
        ui.horizontal(|ui| {
            let offer = state.connection_retry_offer.filter(|_| state.connection_phase == ConnectionPhase::RetryAvailable);
            let response = ui.push_id(("gateway-retry", offer), |ui| {
                ui.add_enabled(offer.is_some(), egui::Button::new("Reintentar conexión"))
            }).inner
                .on_hover_text("Intenta conectar una vez y conserva tus mensajes pendientes.")
                .on_disabled_hover_text(&detail)
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.clicked() && let Some(offer) = offer {
                self.send("connection-retry", "", "", offer.to_string(), "");
            }
            ui.add(egui::Label::new(RichText::new(detail).size(12.).color(self.theme.muted)).truncate());
        });
    }
    fn account_menu(&mut self, ui: &mut egui::Ui, state: &AppSnapshot) {
        let mut sections=super::menus::Sections::new();
        sections.section(ui,true);
        if ui.button("Ajustes").clicked() {
            self.open_account_settings();
            ui.close();
        }
        for (label, target) in [("Ajustes del micrófono…", super::voice::MediaTarget::Input), ("Ajustes de salida de audio…", super::voice::MediaTarget::Output)] {
            if ui.button(label).clicked() {
                self.open_media(target);
                ui.close();
            }
        }
        if state.signed_in {
            if ui.button(if state.self_mute { "Activar micrófono" } else { "Silenciar micrófono" }).clicked() {
                self.simple("toggle-mute");
                ui.close();
            }
            if ui.button(if state.self_deaf { "Reactivar audio" } else { "Ensordecer" }).clicked() {
                self.simple("toggle-deafen");
                ui.close();
            }
        }
        if state.game_activity_available && ui.button("Mostrar actividad en Discord").clicked() {
            self.simple("toggle-game-activity");
            ui.close();
        }
        self.presence_note(ui, state);
        sections.section(ui,true);
        if ui.add_enabled(self.updater.can_check(), egui::Button::new("Buscar actualizaciones")).clicked() {
            self.updater.check(ui.ctx());
            ui.close();
        }
        if super::menus::action(ui,"Diagnóstico local…",true).clicked() {
            crate::diagnostics::open(ui.ctx());ui.close();
        }
        sections.section(ui,true);
        if let Some(me) = &state.current_user {
            if ui.button("Ver mi perfil").clicked() {
                self.send("profile", &me.id, "", "", &state.selected_channel_id);
                ui.close();
            }
        }
        for (value, label) in [
            ("online", "● En línea"),
            ("idle", "◐ Ausente"),
            ("dnd", "⛔ No molestar"),
            ("invisible", "○ Invisible"),
        ] {
            if ui.button(label).clicked() {
                self.choose_presence(state, value);
                ui.close();
            }
        }
        if sections.section(ui,state.signed_in) && super::menus::destructive(ui,"Cerrar sesión",true).clicked() {
            self.confirm(
                "Cerrar sesión",
                "¿Cerrar la sesión de este cliente?",
                UiAction::new("logout"),
            );
            ui.close();
        }
    }
    pub(super) fn draw_members(&mut self, ui: &mut egui::Ui, state: &AppSnapshot) {
        if !state.selected_guild_id.is_empty()
            && (!state.channel_access.known
                || !state.channel_access.can_view
                || !state.channel_access.can_view_members)
        {
            ui.label("La lista de miembros no está disponible en este canal.");
            return;
        }
        let members = if state.selected_guild_id.is_empty() {
            &state.group_members
        } else {
            &state.guild_members
        };
        let total = if !state.selected_guild_id.is_empty() && state.guild_members_note.is_empty() && state.guild_members_total > 0 {
            state.guild_members_total as usize
        } else {
            members.len()
        };
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.), egui::Sense::hover());
        fitted_text(
            ui,
            rect,
            &format!("{} — {total}", if state.guild_members_note.is_empty()||members.is_empty() { "MIEMBROS" } else { "PARTICIPANTES" }),
            12.,
            self.theme.muted,
        );
        if !state.guild_members_note.is_empty() {
            ui.add(egui::Label::new(RichText::new(&state.guild_members_note).size(12.).color(self.theme.muted)).wrap());
        }
        let index = self.shell_rows.members(state);
        let member_height = self.member_row_height();
        let section_height = if self.prefs.discord_layout { 30. } else { 38. };
        theme::vertical_scroll(ui)
            .id_salt(("members", &state.selected_channel_id))
            .max_height(
                (ui.available_height()
                    - if state.guild_members_has_more {
                        64.
                    } else if state.guild_members_partial {
                        30.
                    } else {
                        0.
                    })
                .max(30.),
            )
            .show_viewport(ui, |ui, viewport| {
                ui.spacing_mut().item_spacing.y = 0.;
                MemberIndex::visit(
                    index.as_deref(),
                    members.len(),
                    member_height,
                    section_height,
                    (viewport.min.y - 64.)..(viewport.max.y + 64.),
                    |span| match span {
                        MemberSpan::Section(section) => {
                            let (rect, _) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), section_height),
                                egui::Sense::hover(),
                            );
                            fitted_text(
                                ui,
                                egui::Rect::from_min_max(
                                    rect.left_top() + egui::vec2(7., if self.prefs.discord_layout { 7. } else { 14. }),
                                    rect.right_bottom() - egui::vec2(2., 4.),
                                ),
                                &section.label,
                                12.,
                                self.readable_role(section.color),
                            );
                        }
                        MemberSpan::Member(position) => self.member_row(ui, &members[position], state),
                        MemberSpan::Space(height) => ui.add_space(height),
                    },
                );
            });
        if state.guild_members_partial {
            ui.label(
                RichText::new("Lista parcial")
                    .size(12.)
                    .color(self.theme.muted),
            );
        }
        if state.guild_members_has_more && ui.button("Cargar más miembros").clicked() {
            self.simple("members-more");
        }
    }
    fn readable_role(&self, color: i32) -> Color32 {
        let chosen = role_color(color, self.theme.ink);
        let luminance = |c: Color32| {
            let linear = |v: u8| {
                let v = v as f64 / 255.;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(c.r()) + 0.7152 * linear(c.g()) + 0.0722 * linear(c.b())
        };
        let a = luminance(chosen);
        let b = luminance(self.theme.panel);
        if (a.max(b) + 0.05) / (a.min(b) + 0.05) < 3. {
            self.theme.ink
        } else {
            chosen
        }
    }
    fn member_row_height(&self) -> f32 {
        let base = if self.prefs.discord_layout {
            if self.prefs.compact { 54. } else { 56. }
        } else {
            64.
        };
        base + if self.prefs.spacious { 10. } else { 0. }
    }

    fn member_row(&mut self, ui: &mut egui::Ui, member: &ChannelMember, state: &AppSnapshot) {
        let avatar = if self.prefs.discord_layout { 32. } else { 36. };
        self.person_row(ui, member, state, 14., avatar, self.member_row_height());
    }
    fn person_row(
        &mut self,
        ui: &mut egui::Ui,
        member: &ChannelMember,
        state: &AppSnapshot,
        name_size: f32,
        avatar_size: f32,
        height: f32,
    ) {
        self.emoji_section(ui, ("member-row-emojis", &member.user.id), |this, ui| {
            this.person_row_inner(ui, member, state, name_size, avatar_size, height);
        });
    }

    fn person_row_inner(
        &mut self, ui: &mut egui::Ui, member: &ChannelMember, state: &AppSnapshot,
        name_size: f32, avatar_size: f32, height: f32,
    ) {
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::click());
        let response=response.on_hover_cursor(egui::CursorIcon::PointingHand);
        let live=state.user_presences.get(&member.user.id);
        let presence=live.map(|presence|presence.status.as_str()).unwrap_or(&member.presence);
        let known = state.search_people.iter().find(|person| person.id == member.user.id);
        if (self.prefs.discord_layout || self.prefs.highlight_profiles) && ui.is_enabled()
            && (ui.rect_contains_pointer(rect) || response.has_focus())
        {
            let palette = if self.prefs.highlight_profiles {
                known.and_then(|person| person.nameplate_palette).or(member.user.nameplate_palette)
            } else {
                None
            };
            ui.painter().add(self.identity_highlight(rect, self.theme.hover, palette));
        }
        self.identity_focus(ui, &response);
        let picture = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 8. + avatar_size / 2., rect.center().y),
            egui::Vec2::splat(avatar_size),
        );
        let avatar = ui
            .scope_builder(
                egui::UiBuilder::new()
                    .max_rect(picture)
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| self.avatar(ui, &member.user, presence, avatar_size),
            )
            .inner;
        let left = picture.right() + 10.;
        let right=if state.selected_guild_id.is_empty(){rect.right()-4.}else{
            draw_member_voice_flags(ui,rect,state,&state.selected_guild_id,&member.user.id,None)
        };
        let width = (right - 4. - left).max(0.);
        let name = if !state.selected_guild_id.is_empty() {
            state.guild_display_name(&member.user)
        } else if member.nickname.is_empty() {
            member.user.name.as_str()
        } else {
            member.nickname.as_str()
        };
        let name = format!("{}{}", name, if member.is_owner { " ♛" } else { "" });
        let is_self = state.current_user.as_ref().is_some_and(|user| user.id == member.user.id);
        let local_game = is_self.then(|| own_game(state)).flatten();
        let activities = if matches!(presence, "offline" | "invisible") { &[][..] }
            else { live.map(|presence| presence.activities.as_slice()).unwrap_or(&member.activities) };
        let visible_activities: Vec<_> = activities.iter().take(8).filter(|activity|
            !(is_self && state.game_activity_configured && local_game.is_none() && matches!(activity.kind, 0 | 5)))
            .cloned().collect();
        let activities = visible_activities.as_slice();
        let game = member_game(state,&member.user.id,presence,activities);
        let custom = live.map(|presence| presence.custom_status.as_str()).unwrap_or(&member.custom_status);
        let emoji = live.map(|presence| presence.custom_status_emoji.as_ref()).unwrap_or(member.custom_status_emoji.as_ref());
        let extra_game = has_status(custom, emoji) && !game.is_empty();
        let desktop = self.prefs.discord_layout;
        let extra_top = rect.center().y - if desktop { 26. } else { 29. };
        let name_rect = egui::Rect::from_min_size(
            egui::pos2(left, if extra_game { extra_top } else { rect.center().y - 19. }),
            egui::vec2(width, 21.),
        );
        let name_color = self.readable_role(member.role_color);
        let name_rect = if state.view == "friends" {
            friend_voice_badge(ui, name_rect, state, &member.user.id)
        } else { name_rect };
        let tag = known.filter(|person| person.server_tag.is_some() || person.server_tag_removed)
            .unwrap_or(&member.user).server_tag.as_deref();
        self.fitted_identity(ui, name_rect, &name, name_size, name_color, tag);
        theme::highlighted_control_feedback(&response);
        let fallback = presence_label(presence);
        self.presence_line(
            ui,
            egui::Rect::from_min_size(
                egui::pos2(left, if extra_game { extra_top + if desktop { 18. } else { 21. } } else { rect.center().y + 2. }),
                egui::vec2(width, 18.),
            ),
            custom,
            emoji,
            if local_game.is_some() { &[] } else { activities },
            &game,
            fallback,
        );
        if extra_game {
            let top = extra_top + if desktop { 35. } else { 40. };
            fitted_text(ui, egui::Rect::from_min_size(egui::pos2(left, top), egui::vec2(width, 17.)), &game, 12., self.theme.muted);
        }
        if response.clicked() || avatar.clicked() {
            self.send(
                "profile",
                &member.user.id,
                "",
                "",
                &state.selected_channel_id,
            );
        }
        let response=response.union(avatar);
        let target=super::menus::bind(&response,super::menus::Target::Person(member.user.clone()),state);
        response.context_menu(|ui|if let super::menus::Target::Person(person)=target {self.people_menu(ui,&person,state)});
        ui.advance_cursor_after_rect(rect);
    }
    fn draw_people(&mut self, ui: &mut egui::Ui, state: &AppSnapshot) {
        let filter_id = egui::Id::new((
            "friends-filter",
            state
                .current_user
                .as_ref()
                .map(|person| person.id.as_str())
                .unwrap_or(""),
        ));
        let mut filter = ui
            .ctx()
            .data_mut(|data| data.get_temp::<FriendsFilter>(filter_id))
            .unwrap_or_default();
        let desktop = self.prefs.discord_layout;
        if state.view == "friends" {
            let width = (ui.available_width() - 190.).clamp(140., 420.);
            ui.horizontal_wrapped(|ui| {
                if theme::tab(ui, &self.theme, "Conectados", filter.online_only).clicked() {
                    filter.online_only = true;
                }
                if theme::tab(ui, &self.theme, "Todos", !filter.online_only).clicked() {
                    filter.online_only = false;
                }
                ui.add_sized(
                    [width, 32.],
                    bordered(
                        egui::TextEdit::singleline(&mut filter.query)
                            .id(filter_id.with("search"))
                            .hint_text("Buscar por nombre o usuario"),
                    ).focus_id(filter_id.with("search")),
                );
                if !filter.query.is_empty()
                    && ui
                        .small_button("×")
                        .on_hover_text("Borrar búsqueda de amigos")
                        .clicked()
                {
                    filter.query.clear();
                }
            });
            ui.ctx()
                .data_mut(|data| data.insert_temp(filter_id, filter.clone()));
            ui.separator();
        }
        let requests_filter = FriendsFilter::default();
        let relationships = friends_visible(
            state,
            if state.view == "requests" {
                &requests_filter
            } else {
                &filter
            },
        );
        let count = relationships.len();
        let heading = if state.view == "requests" {
            "SOLICITUDES"
        } else if filter.online_only {
            "CONECTADOS"
        } else {
            "TODOS LOS AMIGOS"
        };
        ui.add_space(8.);
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 32.), egui::Sense::hover());
        fitted_text(
            ui,
            rect,
            &format!("{heading} — {count}"),
            12.,
            self.theme.muted,
        );
        if count == 0 {
            ui.label(if state.view == "requests" {
                "No hay solicitudes pendientes."
            } else if filter.query.trim().is_empty() {
                "No hay amigos en este filtro."
            } else {
                "No hay amigos que coincidan con la búsqueda."
            });
        }
        let identity_height = self.member_row_height();
        let row_height = identity_height + if self.prefs.compact { 0. } else { 8. };
        theme::vertical_scroll(ui).id_salt("friends").show_rows(
            ui,
            row_height,
            relationships.len(),
            |ui, range| {
                for relation in &relationships[range] {
                    let presence = state.user_presences.get(&relation.user.id);
                    let member = ChannelMember {
                        user: relation.user.clone(),
                        presence: presence.map(|p| p.status.clone()).unwrap_or_default(),
                        custom_status: presence.map(|p| p.custom_status.clone()).unwrap_or_else(
                            || match relation.kind {
                                3 => "Solicitud recibida".into(),
                                4 => "Solicitud enviada".into(),
                                _ => String::new(),
                            },
                        ),
                        custom_status_emoji: presence.and_then(|p| p.custom_status_emoji.clone()),
                        activities: presence.map(|p| p.activities.clone()).unwrap_or_default(),
                        ..Default::default()
                    };
                    let (rect, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), row_height),
                        egui::Sense::hover(),
                    );
                    let fill = if ui.rect_contains_pointer(rect) && ui.is_enabled() {
                        self.theme.hover
                    } else {
                        self.theme.panel
                    };
                    if !desktop || fill == self.theme.hover {
                        ui.painter().rect_filled(rect, 8., fill);
                    }
                    if desktop {
                        ui.painter().line_segment([rect.left_top(), rect.right_top()], egui::Stroke::new(1_f32, self.theme.line));
                    }
                    let actions_width = if desktop {
                        if relation.kind == 4 { 44. } else { 86. }
                    } else if relation.kind == 4 {
                        92.
                    } else {
                        170.
                    };
                    let actions = egui::Rect::from_min_max(
                        egui::pos2((rect.right() - actions_width).max(rect.left()), rect.top()),
                        rect.right_bottom(),
                    );
                    let identity = egui::Rect::from_min_max(
                        rect.left_top() + egui::vec2(4., (row_height - identity_height) / 2.),
                        egui::pos2((actions.left() - 8.).max(rect.left()), rect.bottom()),
                    );
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(identity)
                            .layout(Layout::left_to_right(Align::Center)),
                        |ui| self.person_row(ui, &member, state,
                            if desktop { 15. } else { 16. }, if desktop { 34. } else { 40. }, identity_height,
                        ),
                    );
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(actions)
                            .layout(Layout::right_to_left(Align::Center)),
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 7.;
                            let remove = match relation.kind {
                                1 => "Quitar",
                                4 => "Cancelar",
                                _ => "Rechazar",
                            };
                            let active = state.signed_in && !state.busy;
                            let remove_clicked = if desktop {
                                icon_button_styled(ui, Icon::Close, 36., !active, false, Some(self.theme.surface), remove).clicked()
                            } else {
                                ui.add_enabled(active, egui::Button::new(remove).min_size(Vec2::new(74., 36.))).clicked()
                            };
                            if remove_clicked {
                                self.confirm(
                                    "Modificar amistad",
                                    format!(
                                        "¿{} la relación con {}?",
                                        remove.to_lowercase(),
                                        relation.user.name
                                    )
                                    .as_str(),
                                    UiAction::id("remove-friend", &relation.user.id),
                                );
                            }
                            if matches!(relation.kind, 1 | 3) {
                                let accept = relation.kind == 3;
                                let label = if accept { "Aceptar" } else { "Mensaje" };
                                let respond = if desktop {
                                    icon_button_styled(
                                        ui, if accept { Icon::Check } else { Icon::Chat }, 36., !active, false,
                                        Some(self.theme.surface), label,
                                    )
                                } else {
                                    ui.add_enabled(active, theme::primary(&self.theme, label).min_size(Vec2::new(82., 36.)))
                                };
                                if respond.clicked() {
                                    self.send(if accept { "accept-friend" } else { "open-dm" }, &relation.user.id, "", "", "");
                                }
                            }
                        },
                    );

                }
            },
        );
    }
    fn profile_cover(
        &mut self,
        ui: &mut egui::Ui,
        person: &Person,
        details: Option<&ProfileDetails>,
        guild: &str,
        presence: &str,
        size: f32,
    ) -> egui::Response {
        let width = ui.available_width();
        let height = (width * 0.4).clamp(84., 184.);
        let (rect, _) = ui.allocate_exact_size(
            Vec2::new(width, height + size / 2. + 4.),
            egui::Sense::hover(),
        );
        let cover = egui::Rect::from_min_size(rect.min, Vec2::new(width, height));
        let details = details.filter(|details| details.user.id == person.id && !details.is_webhook);
        if ui.is_rect_visible(cover) {
            super::autoscroll::exclude(ui, cover);
            let physical_width = width * ui.ctx().pixels_per_point();
            let side = if self.prefs.lightweight_appearance || physical_width <= 256. { 256 } else { 512 };
            let banner = details.and_then(|details| details.banner_url(guild, side));
            let image = banner.as_deref().and_then(|url| self.pictures.texture_sized(url, side));
            if let Some(texture) = image {
                let source = texture.size_vec2();
                let scale = (width / source.x).max(height / source.y);
                let uv = egui::Rect::from_center_size(
                    egui::pos2(0.5, 0.5),
                    Vec2::new(width / (source.x * scale), height / (source.y * scale)),
                );
                ui.painter().image(texture.id(), cover, uv, Color32::WHITE);
            } else if let Some(color) = details.and_then(|details| details.accent_color) {
                let [_, red, green, blue] = color.to_be_bytes();
                ui.painter().rect_filled(cover, 0., Color32::from_rgb(red, green, blue));
            } else {
                theme::gradient(
                    ui,
                    cover,
                    self.theme.panel.lerp_to_gamma(self.theme.accent_surface, 0.46),
                    self.theme.panel.lerp_to_gamma(Color32::from_rgb(32, 100, 123), 0.50),
                );
            }
            if let Some(source) = banner.as_deref() && width >= 48. {
                let button = egui::Rect::from_min_size(cover.right_top() + Vec2::new(-40., 8.), Vec2::splat(32.));
                let expand = ui.scope_builder(
                    egui::UiBuilder::new().max_rect(button).layout(Layout::left_to_right(Align::Center)),
                    |ui| icon_button_styled(ui, Icon::Maximize, 32., false, false, Some(self.theme.surface), "Ampliar banner de perfil"),
                ).inner;
                #[cfg(test)]
                ui.ctx().data_mut(|data| data.insert_temp(
                    egui::Id::new("profile-banner-expand-test"),
                    (expand.interact_rect, expand.enabled(), expand.hovered()),
                ));
                if expand.clicked() && let Some(url) = details.and_then(|details| details.banner_url(guild, 2048)) {
                    self.viewer = Some(Viewer { url, local_path: None, zoom: 1., pan: Vec2::ZERO });
                }
                if width >= 136. && let Some(error) = self.pictures.image_error(source, side) {
                    let retry_rect = egui::Rect::from_min_size(
                        button.min - Vec2::new(88., 0.),
                        Vec2::new(82., 32.),
                    );
                    if ui.put(retry_rect, egui::Button::new("Reintentar")).on_hover_text(error).clicked() {
                        self.pictures.retry(source, side);
                        ui.ctx().request_repaint();
                    }
                }
            }
        }
        let picture = egui::Rect::from_min_size(
            rect.min + Vec2::new(24., height - size / 2.),
            Vec2::splat(size),
        );
        ui.painter().circle_filled(picture.center(), size / 2. + 5., self.theme.panel);
        let avatar = ui.scope_builder(
            egui::UiBuilder::new().max_rect(picture).layout(Layout::left_to_right(Align::Center)),
            |ui| self.profile_avatar_button(ui, person, presence, size),
        ).inner;
        self.identity_focus(ui, &avatar);
        if avatar.clicked() {
            self.open_profile_avatar(person);
        }
        avatar
    }

    pub(super) fn draw_dm_sidebar(&mut self, ui: &mut egui::Ui, state: &AppSnapshot) {
        self.emoji_section(ui,("dm-profile-emojis",&state.selected_channel_id),|this,ui|this.draw_dm_sidebar_inner(ui,state));
    }
    fn draw_dm_sidebar_inner(&mut self, ui: &mut egui::Ui, state: &AppSnapshot) {
        let Some(item) = state.direct_messages.iter().find(|item| {
            item.id == state.selected_channel_id
                && item.kind == "dm"
                && !item.recipient_id.is_empty()
        }) else {
            ui.label("No hay un perfil disponible para esta conversación.");
            return;
        };
        let id = &item.recipient_id;
        if self.dm_sidebar_user_id != *id {
            self.dm_sidebar_user_id = id.clone();
            self.dm_sidebar_profile = None;
            self.dm_sidebar_loading = true;
            self.send("dm-sidebar-profile", id, "", "", &state.selected_channel_id);
        }
        // Temporarily move the single cached profile so drawing avatars can borrow
        // self mutably without cloning the mutual-user/server lists every frame.
        let details = self
            .dm_sidebar_profile
            .take()
            .filter(|details| details.user.id == *id);
        let person = details
            .as_ref()
            .map(|details| details.user.clone())
            .or_else(|| {
                state
                    .relationships
                    .iter()
                    .find(|relation| relation.user.id == *id)
                    .map(|relation| relation.user.clone())
            })
            .unwrap_or(Person {
                id: id.clone(),
                name: item.name.clone(),
                display_name: item.name.clone(),
                avatar_url: item.icon_url.clone(),
                server_tag: item.recipient_server_tag.clone(),
                nameplate_palette: item.recipient_nameplate,
                ..Default::default()
            });
        let live = state.user_presences.get(id);
        let presence = live
            .map(|presence| presence.status.as_str())
            .or_else(|| details.as_ref().map(|details| details.presence.as_str()))
            .filter(|presence| !presence.is_empty())
            .unwrap_or(&item.presence);
        theme::vertical_scroll(ui)
            .id_salt(("dm-sidebar", id))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let avatar = self.profile_cover(ui, &person, details.as_ref(), "", presence, 66.);
                egui::Frame::new().inner_margin(egui::Margin::symmetric(20, 8)).show(ui, |ui| {
                    let (name_rect, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), 28.),
                        egui::Sense::hover(),
                    );
                    let name = if person.display_name.is_empty() {
                        &person.name
                    } else {
                        &person.display_name
                    };
                    if self.prefs.highlight_profiles && ui.is_enabled()
                        && (ui.rect_contains_pointer(name_rect) || avatar.has_focus()) {
                        let palette = item.recipient_nameplate.or(person.nameplate_palette);
                        ui.painter().add(self.identity_highlight(
                            name_rect.expand2(egui::vec2(3., 0.)), self.theme.hover, palette,
                        ));
                    }
                    let known = state.search_people.iter()
                        .find(|known| known.id == person.id && (known.server_tag.is_some() || known.server_tag_removed));
                    let tag = known.unwrap_or(&person).server_tag.as_deref();
                    self.fitted_identity(ui, name_rect, name, 20., self.theme.ink, tag);
                    if !person.username.is_empty() {
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 21.),
                            egui::Sense::hover(),
                        );
                        fitted_text(
                            ui,
                            rect,
                            &if presence.is_empty() {
                                format!("@{}", person.username)
                            } else {
                                format!("@{} · {}", person.username, presence_label(presence))
                            },
                            13.,
                            self.theme.muted,
                        );
                    }
                    let custom = live
                        .map(|presence| presence.custom_status.as_str())
                        .or_else(|| {
                            details
                                .as_ref()
                                .map(|details| details.custom_status.as_str())
                        })
                        .filter(|text| !text.trim().is_empty())
                        .unwrap_or(&item.subtitle);
                    let emoji = live
                        .and_then(|presence| presence.custom_status_emoji.as_ref())
                        .or_else(|| {
                            details
                                .as_ref()
                                .and_then(|details| details.custom_status_emoji.as_ref())
                        });
                    ui.add_space(12.);
                    ui.separator();
                    ui.add_space(8.);
                    if has_status(custom, emoji) {
                        ui.horizontal_wrapped(|ui| {
                            if let Some(emoji) = emoji {
                                self.emoji(ui, emoji, 17.);
                            }
                            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 19.), egui::Sense::hover());
                            self.fitted_identity(ui, rect, custom, 14., self.theme.ink, None);
                        });
                    }
                    ui.add_space(10.);
                    if ui.add_sized(
                        [ui.available_width(), 40.], theme::primary(&self.theme, "Ver perfil completo"),
                    ).clicked() {
                        self.send("profile", id, "", "", &state.selected_channel_id);
                    }
                    let relationship = state
                        .relationships
                        .iter()
                        .find(|relation| relation.user.id == *id)
                        .map(|relation| relation.kind)
                        .unwrap_or(0);
                    if relationship == 0 && !person.is_bot
                        && ui.add_sized([ui.available_width(), 40.], egui::Button::new("Añadir amigo").fill(self.theme.surface)).clicked() {
                        self.send("add-friend-id", id, "", "", &state.selected_channel_id);
                    }
                    ui.add_space(12.);
                    if let Some(details) = &details {
                        if !details.bio.is_empty() {
                            ui.small("SOBRE MÍ");
                            self.rich_custom_text(ui, &details.bio, state, self.prefs.chat_size);
                            ui.add_space(12.);
                        }
                        if let Some(created) = details.created_at {
                            ui.small("MIEMBRO DESDE");
                            ui.label(profile_date(&created));
                            ui.add_space(12.);
                        }
                        if let Some(since) = details.friends_since {
                            ui.small("AMIGOS DESDE");
                            ui.label(profile_date(&since));
                            ui.add_space(12.);
                        }
                    } else if self.dm_sidebar_loading {
                        ui.label("Cargando perfil…");
                    } else {
                        ui.small("El perfil no está disponible en este momento.");
                        if ui.button("Reintentar").clicked() {
                            self.dm_sidebar_loading = true;
                            self.send("dm-sidebar-profile", id, "", "", &state.selected_channel_id);
                        }
                    }
                    let activities = live
                        .map(|presence| presence.activities.as_slice())
                        .or_else(|| {
                            details
                                .as_ref()
                                .map(|details| details.activities.as_slice())
                        })
                        .unwrap_or(&[]);
                    for entry in activities.iter().filter(|entry| entry.kind != 4).take(4) {
                        ui.small("ACTIVIDAD");
                        ui.horizontal(|ui| {
                            if !entry.large_image_url.is_empty() {
                                self.pictures.image(
                                    ui,
                                    &entry.large_image_url,
                                    Vec2::splat(36.),
                                    false,
                                );
                            }
                            ui.add(egui::Label::new(activity(entry)).wrap());
                        });
                        ui.add_space(10.);
                    }
                    if let Some(details) = &details {
                        if details.mutual_friends_available {
                            let count = details.mutual_friends.len();
                            let friends = if count == 1 { "amigo" } else { "amigos" };
                            ui.label(format!("{count} {friends} en común"));
                        }
                        if details.mutual_guilds_available {
                            let count = details.mutual_guilds.len();
                            let servers = if count == 1 { "servidor" } else { "servidores" };
                            ui.label(format!("{count} {servers} en común"));
                        }
                    }
                });
            });
        self.dm_sidebar_profile = details;
    }
    fn draw_profile(&mut self, ui: &mut egui::Ui, state: &AppSnapshot) {
        self.emoji_section(ui,"profile-emojis",|this,ui|this.draw_profile_inner(ui,state));
    }
    fn draw_profile_inner(&mut self, ui: &mut egui::Ui, state: &AppSnapshot) {
        self.draw_chat_return_header(ui, "return-chat", state);
        let Some(person) = state.profile_user.as_ref() else {
            ui.label("Cargando perfil…");
            return;
        };
        theme::vertical_scroll(ui)
            .id_salt("profile")
            .show(ui, |ui| {
                // set_max_width can also widen a narrow panel, clipping the
                // right side of the banner and both its interactive buttons.
                ui.set_max_width(ui.available_width().min(780.));
                ui.add_space(8.);
                let details = state.profile_details.as_ref();
                let webhook = details.is_some_and(|details| details.is_webhook);
                let presence = details.map(|details| details.presence.as_str()).unwrap_or("");
                let guild = if state.channel_access.can_view { state.selected_guild_id.as_str() } else { "" };
                let avatar = self.profile_cover(ui, person, details, guild, presence, 78.);
                let (rect, identity) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 36.), egui::Sense::hover());
                if self.prefs.highlight_profiles && (identity.hovered() || avatar.has_focus()) {
                    let palette = if webhook { None } else { person.nameplate_palette };
                    ui.painter().add(self.identity_highlight(rect, self.theme.hover, palette));
                }
                let name = if !webhook && !state.selected_guild_id.is_empty()
                        && details.is_some_and(|details| details.guild_id == state.selected_guild_id) {
                    state.guild_display_name(person)
                } else if person.display_name.is_empty() {
                    &person.name
                } else {
                    &person.display_name
                };
                self.fitted_identity(
                    ui, rect, name, 27., self.theme.ink,
                    if webhook { None } else { person.server_tag.as_deref() },
                );
                let handle = match details.filter(|d| d.user.id == person.id && !webhook && !d.pronouns.is_empty()) {
                    Some(d) => format!("@{}  ·  {}", person.username, d.pronouns),
                    None => format!("@{}", person.username),
                };
                ui.label(RichText::new(handle).color(self.theme.muted));
                if webhook || person.is_bot {
                    ui.label(RichText::new(if webhook { "WEBHOOK" } else { "BOT / APLICACIÓN" }).small().strong().color(self.theme.accent));
                }
                if let Some(details) = details {
                    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 20.), egui::Sense::hover());
                    self.presence_line(ui, rect, &details.custom_status, details.custom_status_emoji.as_ref(), &[], "", "");
                }
                if !state.profile_subtitle.is_empty() {
                    ui.add(egui::Label::new(RichText::new(&state.profile_subtitle).color(self.theme.muted)).wrap());
                }
                if !webhook {self.draw_profile_editor(ui,state,person);}
                if !webhook && !state.selected_guild_id.is_empty() {
                    ui.menu_button("Acciones del servidor", |ui| self.draw_member_moderation_menu(ui, person, state));
                }
                ui.add_space(15.);
                if let Some(d) = details {
                    if !d.guild_name.is_empty() {
                        ui.label(
                            RichText::new(format!("EN {}", d.guild_name))
                                .size(12.)
                                .color(self.theme.muted),
                        );
                        if !d.nickname.is_empty() {
                            ui.label(format!("Apodo: {}", d.nickname));
                        }
                        ui.horizontal_wrapped(|ui| {
                            for role in &d.guild_roles {
                                ui.colored_label(
                                    role_color(role.color, self.theme.ink),
                                    format!("● {}", role.name),
                                );
                            }
                        });
                    }
                    if !d.bio.is_empty() {
                        self.rich_custom_text(ui, &d.bio, state, self.prefs.chat_size);
                    }
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.small(if webhook {"IDENTIFICADOR CREADO"} else {"CUENTA CREADA"});
                            ui.label(
                                d.created_at
                                    .map(|t| profile_date(&t))
                                    .unwrap_or_else(|| "No disponible".into()),
                            );
                        });
                        if d.friends_since.is_some()
                            || state
                                .relationships
                                .iter()
                                .any(|r| r.kind == 1 && r.user.id == person.id)
                        {
                            ui.add_space(35.);
                            ui.vertical(|ui| {
                                ui.small("AMIGOS DESDE");
                                ui.label(
                                    d.friends_since
                                        .map(|t| profile_date(&t))
                                        .unwrap_or_else(|| "No disponible".into()),
                                );
                            });
                        }
                    });
                    ui.add_space(20.);
                    ui.horizontal(|ui| {
                        for (i, label) in [
                            "Actividad".to_string(),
                            format!("Amigos en común ({})", d.mutual_friends.len()),
                            format!("Servidores en común ({})", d.mutual_guilds.len()),
                        ]
                        .iter()
                        .enumerate()
                        {
                            if ui.selectable_label(self.profile_tab == i, label).clicked() {
                                self.profile_tab = i;
                            }
                        }
                    });
                    ui.separator();
                    match self.profile_tab {
                        0 => {
                            if d.activities.is_empty() {
                                ui.label("Sin actividad disponible");
                            }
                            for a in d.activities.iter().filter(|a| a.kind != 4).take(8) {
                                egui::Frame::new()
                                    .fill(self.theme.surface)
                                    .corner_radius(8)
                                    .inner_margin(egui::Margin::same(14))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            if !a.large_image_url.is_empty() {
                                                self.pictures.image(
                                                    ui,
                                                    &a.large_image_url,
                                                    Vec2::splat(64.),
                                                    false,
                                                );
                                            }
                                            ui.vertical(|ui| {
                                                ui.label(activity(a));
                                                if let Some(t) = a.started_at {
                                                    ui.small(format!("Desde {}", local_time(&t)));
                                                }
                                            });
                                        });
                                    });
                            }
                        }
                        1 => {
                            if !d.mutual_friends_available {
                                ui.label("Discord no proporcionó esta información");
                            }
                            for friend in d.mutual_friends.iter().take(100) {
                                let member = ChannelMember {
                                    user: friend.clone(),
                                    ..Default::default()
                                };
                                self.member_row(ui, &member, state);
                            }
                        }
                        _ => {
                            if !d.mutual_guilds_available {
                                ui.label("Discord no proporcionó esta información");
                            }
                            for guild in d.mutual_guilds.iter().take(100) {
                                ui.horizontal(|ui| {
                                    self.pictures.image(
                                        ui,
                                        guild.icon_url.as_deref().unwrap_or(""),
                                        Vec2::splat(40.),
                                        true,
                                    );
                                    if ui.button(&guild.name).clicked() {
                                        self.send("guild", &guild.id, "", "", "");
                                    }
                                });
                            }
                        }
                    }
                } else {
                    ui.label("Cargando perfil…");
                }
                ui.add_space(15.);
                if state
                    .current_user
                    .as_ref()
                    .is_none_or(|u| u.id != person.id)
                    && !webhook
                {
                    ui.horizontal(|ui| {
                        if ui.button("Enviar mensaje").clicked() {
                            self.send("open-dm", &person.id, "", "", "");
                        }
                        let kind = state
                            .relationships
                            .iter()
                            .find(|r| r.user.id == person.id)
                            .map(|r| r.kind)
                            .unwrap_or(0);
                        match kind {
                            _ if person.is_bot => {},
                            0 => {
                                if ui.button("Añadir amigo").clicked() {
                                    self.send("add-friend-id", &person.id, "", "", "");
                                }
                            }
                            3 => {
                                if ui.button("Aceptar solicitud").clicked() {
                                    self.send("accept-friend", &person.id, "", "", "");
                                }
                            }
                            4 => {
                                ui.add_enabled(false, egui::Button::new("Solicitud enviada"));
                            }
                            _ => {}
                        }
                    });
                }
            });
    }
}
fn role_color(color: i32, fallback: Color32) -> Color32 {
    if color == 0 {
        fallback
    } else {
        Color32::from_rgb(
            ((color >> 16) & 255) as u8,
            ((color >> 8) & 255) as u8,
            (color & 255) as u8,
        )
    }
}

#[cfg(test)]
mod shell_tests {
    use super::*;
    #[test]
    fn conversation_density_measures_live_presence_and_explicit_subtitles_equally() {
        let live = NavItem {
            kind: "dm".into(),
            presence: "idle".into(),
            has_active_call: true,
            ..Default::default()
        };
        let explicit = NavItem {
            presence: String::new(),
            subtitle: "Ausente".into(),
            ..live.clone()
        };
        for compact in [false, true] {
            assert_eq!(nav_metrics(&live, compact, false, false), nav_metrics(&explicit, compact, false, false));
        }
        for desktop in [false, true] {
            let (_, compact) = nav_metrics(&live, true, false, desktop);
            let (standard_flags, standard) = nav_metrics(&live, false, false, desktop);
            let (spacious_flags, spacious) = nav_metrics(&live, false, true, desktop);
            assert!(compact < standard && standard < spacious);
            assert_ne!(standard_flags, spacious_flags, "row cache must invalidate on density changes");
        }
    }
    #[test]
    fn voice_chat_opens_by_default_and_footer_returns_from_text_in_the_same_guild() {
        let (mut app, mut commands) = harness();
        let mut state = state();
        state.current_user.as_mut().unwrap().id = "100".into();
        state.view = "chat".into();
        state.voice_connected = true;
        state.call_guild_id = "500".into();
        state.selected_guild_id = "500".into();
        state.call_channel_id = "200".into();
        state.selected_channel_id = "200".into();
        state.selected_channel_kind = "voice".into();
        assert!(!crate::ui::voice::call_chat_hidden(&app.ctx, &state, &app.data_dir));
        crate::ui::call_preferences::set_shown(&app.ctx, &app.data_dir, "100", true, false).unwrap();
        assert!(crate::ui::voice::call_chat_hidden(&egui::Context::default(), &state, &app.data_dir));
        state.selected_channel_id = "201".into();
        state.selected_channel_kind = "text".into();
        assert!(!crate::ui::voice::call_chat_hidden(&app.ctx, &state, &app.data_dir));
        extracted_frame(&mut app, &state, vec![]);
        let output = extracted_frame(&mut app, &state, vec![]);
        let pos = text(&output, "Volver ↗").unwrap();
        for pressed in [true, false] {
            extracted_frame(&mut app, &state, pointer(pos, egui::PointerButton::Primary, pressed));
        }
        let action = std::iter::from_fn(|| commands.try_recv().ok())
            .find(|a| a.kind == "return-active-call").unwrap();
        assert_eq!(action.id, "200");
    }
    #[test]
    fn chat_retry_is_visible_and_clickable_during_a_healthy_call() {
        for desktop in [false, true] {
            for width in [640., 1280.] {
                let (mut app, mut commands) = harness();
                app.prefs.discord_layout = desktop;
                let mut state = state();
                state.voice_connected = true;
                state.connection_phase = ConnectionPhase::RetryAvailable;
                state.connection_retry_offer = Some(42);
                let ctx = app.ctx.clone();
                let mut draw = |events| ctx.run(egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 700.))),
                    events, ..Default::default()
                }, |ctx| app.draw_shell(ctx, &state));
                draw(vec![]);
                let output = draw(vec![]);
                let pos = text(&output, "Reintentar conexión").expect("missing chat retry during a call");
                for pressed in [true, false] {
                    draw(pointer(pos, egui::PointerButton::Primary, pressed));
                }
                let mut retries = Vec::new();
                while let Ok(action) = commands.try_recv() {
                    if action.kind == "connection-retry" { retries.push(action.extra); }
                }
                assert_eq!(retries, ["42"], "desktop={desktop} width={width}");
            }
        }
    }
    #[test]
    fn friend_voice_is_additive_to_dm_and_friends_status_in_both_styles() {
        for desktop in [false, true] {
            let (mut app, _) = harness();
            app.prefs.discord_layout = desktop;
            let mut s = state();
            s.friends_in_voice.insert("person".into());
            s.user_presences.insert("person".into(), notdiscord_core::models::UserPresence {
                status: "idle".into(), custom_status: "Estado base".into(), ..Default::default()
            });
            let dm = NavItem {id:"23".into(), kind:"dm".into(), recipient_id:"person".into(),
                name:"Persona".into(), presence:"idle".into(), subtitle:"Estado base".into(), ..Default::default()};
            let ctx = app.ctx.clone();
            let output = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.nav_row(ui, &dm, &s));
            });
            assert!(text(&output, "En voz").is_some());
            assert!(text(&output, "Estado base").is_some());
            let people = frame(&mut app, &s, Vec::new(), 1., false);
            assert!(text(&people, "En voz").is_some());
            s.friends_in_voice.clear();
            let people = frame(&mut app, &s, Vec::new(), 2., false);
            assert!(text(&people, "En voz").is_none());
        }
    }
    #[test]
    fn retry_click_belongs_to_the_offer_that_received_the_press() {
        let (mut app, mut commands) = harness();
        let mut state = state();
        state.connection_phase = ConnectionPhase::RetryAvailable;
        state.connection_retry_offer = Some(7);
        let ctx = app.ctx.clone();
        let mut draw = |state: &AppSnapshot, events: Vec<egui::Event>| {
            ctx.run(egui::RawInput {events, ..Default::default()}, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.draw_connection_notice(ui, state, false));
            })
        };
        let output = draw(&state, vec![]);
        let pos = text(&output, "Reintentar conexión").unwrap();
        draw(&state, pointer(pos, egui::PointerButton::Primary, true));
        state.connection_retry_offer = Some(8);
        draw(&state, pointer(pos, egui::PointerButton::Primary, false));
        assert!(commands.try_recv().is_err());
        for pressed in [true, false] {
            draw(&state, pointer(pos, egui::PointerButton::Primary, pressed));
        }
        let action = commands.try_recv().unwrap();
        assert_eq!((action.kind.as_str(), action.extra.as_str()), ("connection-retry", "8"));
        state.connection_phase = ConnectionPhase::Cooldown;
        state.connection_retry_offer = None;
        for pressed in [true, false] {
            draw(&state, pointer(pos, egui::PointerButton::Primary, pressed));
        }
        assert!(commands.try_recv().is_err());
    }
    /// Use the same extraction boundary as NotDiscordUi::update: helpers must
    /// consume the frame snapshot while self.state temporarily holds welcome.
    fn extracted_frame(app:&mut NotDiscordUi,state:&AppSnapshot,events:Vec<egui::Event>)->egui::FullOutput {
        app.state=state.clone();
        let state=std::mem::replace(&mut app.state,AppSnapshot::welcome());
        let ctx=app.ctx.clone();
        let output=ctx.run(egui::RawInput {
            screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1280.,900.))),events,..Default::default()
        },|ctx| {
            assert!(!app.state.signed_in);
            assert!(app.state.selected_channel_id.is_empty());
            app.draw_shell(ctx,&state);
            assert!(app.state.selected_channel_id.is_empty());
        });
        app.state=state;
        output
    }
    #[test]
    fn profile_return_uses_the_extracted_frame_from_sidebar_member_and_history_origins() {
        for origin in ["dm-sidebar","group-member","history-author","pins-author"] {
            for offline in [false,true] {
                let (mut app,mut commands)=harness();
                app.ctx.style_mut(|style|style.animation_time=0.);
                app.prefs.show_dm_profile=true;app.prefs.show_group_members=true;app.prefs.send_typing=false;
                let peer=Person {id:"300".into(),name:"Frame peer".into(),username:"framepeer".into(),..Default::default()};
                let mut state=AppSnapshot {signed_in:true,notification_generation:7,
                    current_user:Some(Person {id:"100".into(),name:"Local user".into(),..Default::default()}),
                    selected_channel_id:"200".into(),selected_channel_kind:"dm".into(),view:"chat".into(),
                    channel_access:ChannelAccess::private(),self_presence:"online".into(),
                    connection_phase:if offline {ConnectionPhase::RetryAvailable}else{ConnectionPhase::Synchronized},
                    ..Default::default()};
                state.direct_messages=vec![NavItem {id:"200".into(),kind:"dm".into(),name:"Synthetic DM".into(),recipient_id:peer.id.clone(),..Default::default()}];
                app.dm_sidebar_user_id=peer.id.clone();
                app.dm_sidebar_profile=Some(ProfileDetails {user:peer.clone(),..Default::default()});
                if origin=="group-member" {
                    state.selected_channel_kind="group".into();state.direct_messages[0].kind="group".into();
                    state.group_members=vec![ChannelMember {user:peer.clone(),..Default::default()}];
                }
                if matches!(origin,"history-author"|"pins-author") {
                    state.view=if origin=="history-author" {"history"}else{"pins"}.into();
                    let message=ChatMessage {id:"400".into(),channel_id:"200".into(),author:peer.clone(),content:"Retained message".into(),..Default::default()};
                    state.messages=vec![message.clone()].into();state.pinned_messages=vec![message];
                }
                app.drafts.insert("200".into(),Draft {text:"Retained frame draft".into(),..Default::default()});
                let original_view=state.view.clone();
                let mut output=extracted_frame(&mut app,&state,vec![]);
                for _ in 0..3 {output=extracted_frame(&mut app,&state,vec![]);}
                let entry=text(&output,if origin=="dm-sidebar" {"Ver perfil completo"}else{"Frame peer"}).expect("profile entry from the actual shell frame");
                for pressed in [true,false] {extracted_frame(&mut app,&state,pointer(entry,egui::PointerButton::Primary,pressed));}
                let opened=std::iter::from_fn(||commands.try_recv().ok()).find(|action|action.kind=="profile").expect("entry opens the requested profile");
                assert_eq!((opened.id.as_str(),opened.channel_id.as_str()),("300","200"));
                let position=app.positions.get("200").map(|position|position.offset);
                state.view="profile".into();state.profile_user=Some(peer);
                for _ in 0..3 {output=extracted_frame(&mut app,&state,vec![]);}
                let back=text(&output,"← Volver al chat").expect("profile return button");
                for _ in 0..2 {
                    for pressed in [true,false] {extracted_frame(&mut app,&state,pointer(back,egui::PointerButton::Primary,pressed));}
                }
                let returned=std::iter::from_fn(||commands.try_recv().ok()).filter(|action|action.kind=="return-chat").collect::<Vec<_>>();
                assert_eq!(returned.len(),2);
                for action in returned {
                    assert_eq!(action.channel_id,"200");
                    assert_eq!(serde_json::from_str::<Value>(&action.extra).unwrap()["navigationContext"],
                        serde_json::json!({"account":"100","generation":7,"guild":"","view":"profile"}));
                }
                state.view=original_view;state.profile_user=None;
                extracted_frame(&mut app,&state,vec![]);
                assert_eq!(app.drafts["200"].text,"Retained frame draft");
                if let Some(position)=position {assert_eq!(app.positions["200"].offset,position);}
            }
        }
    }
    fn voice_rings(output:&egui::FullOutput)->Vec<(egui::Pos2,f32,egui::Rect)> {
        fn collect(shape:&egui::Shape,clip:egui::Rect,rings:&mut Vec<(egui::Pos2,f32,egui::Rect)>) {
            match shape {
                egui::Shape::Circle(circle) if (circle.stroke.width == 3.
                    || circle.stroke.width == 1.5 && circle.radius == 12.)
                    && circle.stroke.color == presence_color("online") =>
                {
                    rings.push((circle.center, circle.radius, clip));
                }
                egui::Shape::Vec(shapes)=>for shape in shapes {collect(shape,clip,rings);},
                _=>{},
            }
        }
        let mut rings=Vec::new();
        for shape in &output.shapes {collect(&shape.shape,shape.clip_rect,&mut rings);}
        rings
    }
    #[test]
    fn account_and_call_voice_circles_share_the_same_frame_signal_and_silence_guards() {
        let (mut app,mut commands)=harness();
        // Area fades tint its Painter colors until animation_time elapses.
        // This fixture compares the settled paint on both actual surfaces.
        app.ctx.style_mut(|style|style.animation_time=0.);
        app.prefs.show_dm_profile=false;app.prefs.show_group_members=false;app.prefs.send_typing=false;
        let me=Person {id:"100".into(),name:"Speaking self".into(),..Default::default()};
        let state=AppSnapshot {signed_in:true,current_user:Some(me.clone()),view:"chat".into(),
            selected_channel_id:"200".into(),selected_channel_kind:"dm".into(),channel_access:ChannelAccess::private(),
            voice_connected:true,voice_encryption_ready:true,call_channel_id:"200".into(),call_instance_id:42,
            self_presence:"online".into(),call_participants:vec![CallParticipant {user:me,is_self:true,speaking:true,..Default::default()}],
            ..Default::default()};
        for cause in ["none","waiting-peer","silent","mute","deaf","server-mute","server-deaf","self-mute","self-deaf","left","attempt","identity","participant-owner"] {
            let mut snapshot=state.clone();
            match cause {
                "silent"=>snapshot.call_participants[0].speaking=false,
                "mute"=>snapshot.call_participants[0].self_mute=true,
                "deaf"=>snapshot.call_participants[0].self_deaf=true,
                "server-mute"=>snapshot.call_participants[0].server_mute=true,
                "server-deaf"=>snapshot.call_participants[0].server_deaf=true,
                "self-mute"=>snapshot.self_mute=true,
                "self-deaf"=>snapshot.self_deaf=true,
                "left"=>snapshot.voice_connected=false,
                "waiting-peer"=>snapshot.voice_encryption_ready=false,
                "attempt"=>snapshot.call_instance_id=0,
                "identity"=>snapshot.current_user.as_mut().unwrap().id="101".into(),
                "participant-owner"=>snapshot.call_participants[0].is_self=false,
                _=>{},
            }
            for _ in 0..3 {extracted_frame(&mut app,&snapshot,vec![]);}
            let output=extracted_frame(&mut app,&snapshot,vec![]);
            let rings=voice_rings(&output);
            let visible = matches!(cause, "none" | "waiting-peer");
            assert_eq!(rings.len(),if visible {2}else{0},"both surfaces must agree for {cause}");
            if visible {
                let account=app.ctx.data(|data|data.get_temp::<egui::Rect>(egui::Id::new("account-avatar"))).expect("painted account avatar");
                let gallery=app.ctx.data(|data|data.get_temp::<egui::Rect>(egui::Id::new(("participant-avatar","account:100:call:200:42","100")))).expect("painted call participant avatar");
                assert!(account.center().distance(gallery.center())>54.,"the fixture must expose two distinct surfaces");
                assert_eq!(rings.iter().filter(|(center,radius,_)|center.distance(account.center())<0.1&&*radius==22.).count(),1,"40-point account avatar has its own outer ring");
                assert_eq!(rings.iter().filter(|(center,radius,_)|center.distance(gallery.center())<0.1&&*radius==29.).count(),1,"54-point gallery avatar has its own outer ring");
                for (center,radius,clip) in rings {
                    let bounds=egui::Rect::from_center_size(center,egui::Vec2::splat((radius+1.5)*2.));
                    assert!(clip.contains_rect(bounds),"the full speaking stroke must be inside its visible clip");
                }
            }
        }
        let mut elsewhere=state.clone();elsewhere.selected_channel_id="201".into();
        for _ in 0..3 {extracted_frame(&mut app,&elsewhere,vec![]);}
        assert_eq!(voice_rings(&extracted_frame(&mut app,&elsewhere,vec![])).len(),1,
            "the account signal remains visible when the call panel belongs to another conversation");
        assert!(!super::super::voice::call_panel_visible(&elsewhere));
        for (kind, guild) in [("voice", "500"), ("dm", ""), ("group", "")] {
            let mut room = state.clone();
            room.selected_channel_kind = kind.into();
            room.selected_guild_id = guild.into();
            room.call_guild_id = guild.into();
            room.call_participants.push(CallParticipant {
                user: Person {
                    id: "300".into(),
                    name: "Speaking peer".into(),
                    ..Default::default()
                },
                speaking: true,
                ..Default::default()
            });
            if !guild.is_empty() {
                room.guilds = vec![NavItem {id: guild.into(), name: "Synthetic guild".into(), kind: "guild".into(), ..Default::default()}];
                room.channels = vec![NavItem {id: "200".into(), name: "Synthetic voice".into(), kind: "voice".into(), ..Default::default()}];
                room.guild_voice_members = room.call_participants.iter().map(|participant|
                    notdiscord_core::guild_settings::GuildVoiceMember {
                        guild_id: guild.into(),
                        channel_id: "200".into(),
                        user: participant.user.clone(),
                        ..Default::default()
                    }).collect();
            }
            for encrypted in [true, false] {
                room.voice_encryption_ready = encrypted;
                for _ in 0..3 { extracted_frame(&mut app, &room, vec![]); }
                let rings = voice_rings(&extracted_frame(&mut app, &room, vec![]));
                let remote = app.ctx.data(|data| {
                    data.get_temp::<egui::Rect>(egui::Id::new(("participant-avatar", "account:100:call:200:42", "300")))
                }).expect("painted remote participant tile");
                assert_eq!(rings.iter().filter(|(center, _, _)| center.distance(remote.center()) < 0.1).count(),
                    encrypted as usize, "remote voice activity in {kind}");
                let list_rings = rings.iter().filter(|(_, radius, _)| *radius == 12.).count();
                assert_eq!(list_rings, if guild.is_empty() {0} else {1 + encrypted as usize},
                    "server voice member list in {kind}");
                assert_eq!(rings.len() - list_rings, if encrypted {3} else {2}, "local voice activity in {kind}");
            }
        }
        assert!(commands.try_recv().is_err(),"a speaking ring cannot start a detector, capture or network query");
    }
    #[test]
    fn category_title_right_edge_toggles_children_in_the_same_frame_without_actions() {
        let (mut app,mut commands)=harness(); let ctx=app.ctx.clone();
        let mut state=state(); state.selected_guild_id="50".into();
        state.channels=vec![NavItem{id:"10".into(),kind:"category".into(),name:"Category".into(),..Default::default()},
            NavItem{id:"20".into(),parent_id:"10".into(),kind:"text".into(),name:"Child".into(),..Default::default()},
            NavItem{id:"30".into(),kind:"text".into(),name:"Uncategorized".into(),..Default::default()}];
        let draw=|app:&mut NotDiscordUi,events|ctx.run(egui::RawInput{
            screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(360.,250.))),events,..Default::default()
        },|ctx|{egui::CentralPanel::default().show(ctx,|ui|{
            let index = app.shell_rows.navigation(&state);
            let mut collapsed = collapsed_categories(ctx, &state);
            for (position, row) in index.rows(&state) {
                let NavigationRow::Item(item) = row else { continue; };
                if collapsed.as_ref().is_some_and(|values| index.hidden_by_category(&state, values, position)) {
                    continue;
                }
                app.nav_row(ui, item, &state);
                if item.kind == "category" {
                    collapsed = collapsed_categories(ctx, &state);
                }
            }
        });});
        for _ in 0..3 {draw(&mut app,vec![]);}
        let point=egui::pos2(330.,22.);
        draw(&mut app,pointer(point,egui::PointerButton::Primary,true));
        let closed=draw(&mut app,pointer(point,egui::PointerButton::Primary,false));
        assert!(text(&closed,"Child").is_none());assert!(text(&closed,"▸ Category").is_some());
        assert!(text(&closed,"Uncategorized").is_some());
        draw(&mut app,pointer(point,egui::PointerButton::Primary,true));
        let open=draw(&mut app,pointer(point,egui::PointerButton::Primary,false));
        assert!(text(&open,"Child").is_some());assert!(text(&open,"▾ Category").is_some());
        assert!(commands.try_recv().is_err());
    }
    #[test]
    fn conversation_names_follow_unread_even_when_pinned_selected_or_muted() {
        let (mut app, _) = harness();
        let ctx = app.ctx.clone();
        let mut state = state();
        state.selected_channel_id = "20".into();
        app.prefs.color_name_emojis = true;
        for (kind, pin, name) in [("dm",true,"Café 🎁"), ("group",false,"Café"), ("text",false,"Café")] {
            let mut item = NavItem { id:"20".into(), kind:kind.into(), name:name.into(),
                is_pinned:pin, is_muted:true, ..Default::default() };
            for unread in [false, true, false] {
                item.unread = unread;
                let frame = ctx.run(egui::RawInput::default(), |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.nav_row(ui, &item, &state));
                });
                let font = frame.shapes.iter().find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.job.text.trim_start().starts_with("Café") =>
                        text.galley.job.sections.first().map(|s| s.format.font_id.clone()),
                    _ => None,
                }).expect("visible conversation name");
                assert_eq!(font, if unread {theme::author_font_id(16.)} else {egui::FontId::proportional(16.)});
            }
        }
    }
    #[test]
    fn disabled_notification_channel_uses_the_same_muted_ink_as_placeholders_in_both_themes() {
        let (mut app,_)=harness();let ctx=app.ctx.clone();let mut state=state();state.selected_channel_id="20".into();
        let mut item=NavItem{id:"20".into(),kind:"text".into(),name:"Muted channel".into(),notifications_disabled:true,..Default::default()};
        fn color(shape:&egui::Shape)->Option<Color32>{match shape{
            egui::Shape::Text(text)if text.galley.job.text=="Muted channel"=>text.galley.job.sections.first().map(|section|section.format.color),
            egui::Shape::Vec(shapes)=>shapes.iter().find_map(color),_=>None}}
        for background in ["#313338","#F4F4F4"]{
            app.prefs.background=background.into();app.theme=Theme::from_preferences(&app.prefs);app.theme.apply(&ctx,&app.prefs);
            for disabled in [true,false]{item.notifications_disabled=disabled;
                let output=ctx.run(egui::RawInput::default(),|ctx|{egui::CentralPanel::default().show(ctx,|ui|app.nav_row(ui,&item,&state));});
                assert_eq!(output.shapes.iter().find_map(|shape|color(&shape.shape)),Some(if disabled{app.theme.muted}else{app.theme.ink}));
                assert_eq!(ctx.style().visuals.weak_text_color(),app.theme.muted);
            }
        }
    }
    #[test]
    fn member_game_text_updates_alongside_custom_status_and_hides_when_offline_or_private() {
        let (mut app,mut commands)=harness();let ctx=app.ctx.clone();let mut state=state();
        let member=ChannelMember{user:Person{id:"person".into(),name:"Player".into(),..Default::default()},presence:"online".into(),custom_status:"Custom status".into(),
            activities:vec![PresenceActivity{kind:0,name:"First game".into(),..Default::default()}],..Default::default()};
        let draw=|app:&mut NotDiscordUi,state:&AppSnapshot|ctx.run(egui::RawInput::default(),|ctx|{egui::CentralPanel::default().show(ctx,|ui|app.member_row(ui,&member,state));});
        let output=draw(&mut app,&state);assert!(text(&output,"Custom status").is_some());assert!(text(&output,"Jugando a First game").is_some());
        state.user_presences.insert("person".into(),UserPresence{status:"online".into(),activities:vec![PresenceActivity{kind:0,name:"Second game".into(),..Default::default()}],..Default::default()});
        let output=draw(&mut app,&state);assert!(text(&output,"Jugando a Second game").is_some());assert!(text(&output,"Jugando a First game").is_none());
        state.user_presences.get_mut("person").unwrap().status="offline".into();
        assert!(text(&draw(&mut app,&state),"Jugando a Second game").is_none());
        state.current_user=Some(member.user.clone());state.game_activity_configured=true;state.game_activity_enabled=false;
        state.user_presences.get_mut("person").unwrap().status="online".into();
        assert!(text(&draw(&mut app,&state),"Jugando a Second game").is_none());
        assert!(commands.try_recv().is_err());
    }
    #[test]
    fn game_and_voice_footer_reserve_both_sidebars_and_release_the_space_without_overlap() {
        let (mut app,mut commands)=harness();let ctx=app.ctx.clone();let mut state=state();
        state.game_activity_running=true;state.game_activity_configured=true;state.game_activity_enabled=true;
        state.self_presence="online".into();state.custom_activity_label="Offline fixture game".into();
        state.voice_connected=true;state.call_channel_name="Fixture voice".into();
        for (height,zoom) in [(700.,1.),(500.,1.5),(350.,1.)]{
            ctx.set_zoom_factor(zoom);
            let draw=|app:&mut NotDiscordUi,state:&AppSnapshot|ctx.run(egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1200.,height))),..Default::default()},|ctx|app.draw_shell(ctx,state));
            for _ in 0..3{draw(&mut app,&state);}
            let output=draw(&mut app,&state);assert!(text(&output,if height<420.{"Jugando a Offline fixture game"}else{"Offline fixture game"}).is_some());
            let footer=ctx.data(|data|data.get_temp::<egui::Rect>(egui::Id::new("left-footer-rect"))).unwrap();
            assert!(footer.top()>=0.&&footer.bottom()<=height+1.);
            if height>=420. {
                fn painted_text(shape:&egui::Shape,label:&str)->Option<egui::Rect>{match shape{
                    egui::Shape::Text(text)if text.galley.job.text==label=>Some(egui::Rect::from_min_size(text.pos,text.galley.size())),
                    egui::Shape::Vec(shapes)=>shapes.iter().find_map(|shape|painted_text(shape,label)),_=>None}}
                fn horizontal_lines(shape:&egui::Shape,footer:egui::Rect,lines:&mut Vec<f32>){match shape{
                    egui::Shape::LineSegment{points,..}if (points[0].y-points[1].y).abs()<0.1
                        && (points[1].x-points[0].x).abs()>80. && footer.contains(points[0]) && footer.contains(points[1])=>lines.push(points[0].y),
                    egui::Shape::Vec(shapes)=>for shape in shapes{horizontal_lines(shape,footer,lines)},_=>{}}}
                let detail=output.shapes.iter().find_map(|shape|painted_text(&shape.shape,"Fixture voice · 0 participantes")).unwrap();
                let name=output.shapes.iter().find_map(|shape|painted_text(&shape.shape,"Yo")).unwrap();
                let mut separators=Vec::new();for shape in &output.shapes{horizontal_lines(&shape.shape,footer,&mut separators);}
                assert!(name.top()>=detail.bottom()+2.,"Account name must remain below the voice detail: {name:?} vs {detail:?}");
                assert!(separators.iter().any(|y|*y>detail.bottom()&&*y<name.top()),"A separator must fit between detail and account name: {separators:?}, {detail:?}, {name:?}");
                assert!(!separators.iter().any(|y|*y>=detail.top()&&*y<=detail.bottom()),"No separator may cross the painted voice detail");
            }
            for key in ["rail-reserved-rect","navigation-reserved-rect"]{
                let reserved=ctx.data(|data|data.get_temp::<egui::Rect>(egui::Id::new(key))).unwrap();
                assert!(reserved.bottom()<=footer.top()+1.,"{key}: {reserved:?} vs {footer:?}");
            }
            let active_top=footer.top();state.game_activity_running=false;state.voice_connected=false;
            for _ in 0..3{draw(&mut app,&state);}
            let output=draw(&mut app,&state);assert!(text(&output,"Offline fixture game").is_none());
            let footer=ctx.data(|data|data.get_temp::<egui::Rect>(egui::Id::new("left-footer-rect"))).unwrap();assert!(footer.top()>active_top);
            state.game_activity_running=true;state.voice_connected=true;
        }
        assert!(commands.try_recv().is_err());
    }

    #[test]
    fn call_strip_spans_the_account_and_error_notice_does_not_move_it() {
        let (mut app, mut commands) = harness();
        let ctx = app.ctx.clone();
        ctx.style_mut(|style| style.animation_time = 0.);
        let mut state = state();
        state.voice_connected = true;
        state.call_channel_name = "Llamada sintética".into();
        for width in [760., 1280.] {
            let draw = |app: &mut NotDiscordUi, events| ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 700.))),
                events,
                ..Default::default()
            }, |ctx| app.draw_shell(ctx, &state));
            for _ in 0..3 { draw(&mut app, vec![]); }
            let footer = || ctx.data(|data| data.get_temp::<egui::Rect>(egui::Id::new("left-footer-rect"))).unwrap();
            let account = footer();
            let output = draw(&mut app, vec![]);
            let (clip, strip) = output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Rect(rect) if rect.fill == app.theme.panel && (rect.rect.height() - CALL_STRIP_HEIGHT).abs() < 0.1 => {
                    Some((shape.clip_rect, rect.rect))
                }
                _ => None,
            }).expect("active call strip");
            assert_eq!((strip.left(), strip.right()), (account.left(), account.right()));
            assert!(clip.contains_rect(strip));
            assert!((strip.bottom() - (account.bottom() - ACCOUNT_HEIGHT)).abs() <= 6.,
                "The strip meets the account row at its separator: {strip:?}, {account:?}");

            app.error = "No se pudo completar la acción sintética.".into();
            for _ in 0..3 { draw(&mut app, vec![]); }
            let output = draw(&mut app, vec![]);
            let message = text(&output, &app.error).expect("error text");
            assert!(message.y < 100.);
            assert_eq!(account, footer());
            let close = egui::pos2(width - 39., message.y);
            for pressed in [true, false] {
                draw(&mut app, pointer(close, egui::PointerButton::Primary, pressed));
            }
            assert!(app.error.is_empty());
            assert_eq!(account, footer());
        }
        assert!(commands.try_recv().is_err());
    }
    #[test]
    fn guild_notification_options_emit_only_the_clicked_minimal_patch_and_pending_blocks_more() {
        let (mut app,mut commands)=harness(); let ctx=app.ctx.clone();
        let mut state=state(); state.signed_in=true; state.selected_guild_id="original".into();
        let mut item=NavItem {id:"50".into(),kind:"guild".into(),name:"Target server".into(),..Default::default()};
        item.guild_notifications.message_notifications=Some(1);
        item.guild_notifications.suppress_everyone_known=true; item.guild_notifications.suppress_roles_known=true;
        let draw=|app:&mut NotDiscordUi,item:&NavItem,events|ctx.run(egui::RawInput {
            screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(650.,450.))),events,..Default::default()
        },|ctx|{egui::CentralPanel::default().show(ctx,|ui|app.guild_notification_options(ui,item,&state));});
        for _ in 0..3 {draw(&mut app,&item,vec![]);} assert!(commands.try_recv().is_err(),"Rendering must not fetch or write settings");
        let output=draw(&mut app,&item,vec![]); let point=text(&output,"Nada").unwrap();
        for pressed in [true,false] {draw(&mut app,&item,pointer(point,egui::PointerButton::Primary,pressed));}
        let action=commands.try_recv().unwrap(); assert_eq!((action.kind.as_str(),action.id.as_str()),("guild-notifications","50"));
        assert_eq!(serde_json::from_str::<Value>(&action.text).unwrap(),serde_json::json!({"message_notifications":2}));
        assert!(commands.try_recv().is_err()); assert_eq!(state.selected_guild_id,"original");
        let output=draw(&mut app,&item,vec![]); let point=text(&output,"Suprimir menciones de roles").unwrap();
        for pressed in [true,false] {draw(&mut app,&item,pointer(point,egui::PointerButton::Primary,pressed));}
        let action=commands.try_recv().unwrap();assert_eq!(serde_json::from_str::<Value>(&action.text).unwrap(),serde_json::json!({"suppress_roles":true}));
        item.guild_notifications.pending=true;
        let output=draw(&mut app,&item,vec![]); let point=text(&output,"Todos los mensajes").unwrap();
        for pressed in [true,false] {draw(&mut app,&item,pointer(point,egui::PointerButton::Primary,pressed));}
        assert!(commands.try_recv().is_err());
    }
    #[test]
    fn hiding_muted_channels_includes_category_mutes_but_preserves_the_open_channel() {
        let mut state=state();state.selected_guild_id="50".into();state.selected_channel_id="21".into();
        let mut guild=NavItem {id:"50".into(),kind:"guild".into(),..Default::default()};guild.guild_notifications.hide_muted_channels=true;state.guilds=vec![guild];
        state.channels=vec![NavItem {id:"10".into(),kind:"category".into(),is_muted:true,..Default::default()},
            NavItem {id:"21".into(),kind:"text".into(),parent_id:"10".into(),..Default::default()},
            NavItem {id:"22".into(),kind:"text".into(),parent_id:"10".into(),..Default::default()},
            NavItem {id:"30".into(),kind:"text".into(),..Default::default()},NavItem {id:"31".into(),kind:"text".into(),is_muted:true,..Default::default()}];
        let visible=navigation_rows(&state).into_iter().filter_map(|row|match row{NavigationRow::Item(item)=>Some(item.id.clone()),_=>None}).collect::<Vec<_>>();
        assert_eq!(visible,["10","21","30"]);
        state.guilds[0].guild_notifications.hide_muted_channels=false;
        assert_eq!(navigation_rows(&state).len(),5);
    }
    #[test]
    fn bot_and_webhook_profiles_show_their_identity_without_impossible_friend_actions() {
        let (mut app,_,mut actions)=super::super::tests::harness();let ctx=app.ctx.clone();
        let bot=Person {id:"400".into(),name:"Bot visible".into(),username:"bot_name".into(),is_bot:true,..Default::default()};
        let mut state=AppSnapshot {view:"profile".into(),signed_in:true,profile_user:Some(bot.clone()),profile_details:Some(ProfileDetails{user:bot,..Default::default()}),..Default::default()};
        let frame=|app:&mut NotDiscordUi,state:&AppSnapshot|ctx.run(egui::RawInput {screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1000.,900.))),..Default::default()},|ctx| {
            egui::CentralPanel::default().show(ctx,|ui|app.draw_profile(ui,state));
        });
        for webhook in [false,true] {
            state.profile_details.as_mut().unwrap().is_webhook=webhook;
            for _ in 0..3 {frame(&mut app,&state);}
            let output=frame(&mut app,&state);
            assert!(text(&output,if webhook {"WEBHOOK"}else{"BOT / APLICACIÓN"}).is_some());
            assert!(text(&output,"Bot visible").is_some());assert!(text(&output,"Añadir amigo").is_none());
            assert_eq!(text(&output,"Enviar mensaje").is_some(),!webhook);
            assert!(actions.try_recv().is_err());
        }
    }
    #[test]
    fn guild_voice_chat_and_connect_are_distinct_and_duplicate_joins_are_disabled() {
        let (mut app,_,mut actions)=super::super::tests::harness();let ctx=app.ctx.clone();
        let mut state=AppSnapshot {signed_in:true,voice_available:true,selected_guild_id:"500".into(),..Default::default()};
        let item=NavItem {id:"200".into(),kind:"voice".into(),name:"Voz de prueba".into(),..Default::default()};
        let frame=|app:&mut NotDiscordUi,state:&AppSnapshot,events|ctx.run(egui::RawInput {screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(400.,250.))),events,..Default::default()},|ctx| {
            egui::CentralPanel::default().show(ctx,|ui|app.nav_row(ui,&item,state));
        });
        for _ in 0..3 {frame(&mut app,&state,vec![]);}
        let name=egui::pos2(120.,25.);
        for pressed in [true,false] {frame(&mut app,&state,pointer(name,egui::PointerButton::Primary,pressed));}
        assert_eq!(actions.try_recv().unwrap().kind,"channel");assert!(actions.try_recv().is_err(),"Opening chat alone must not join audio");
        let connect=ctx.data(|data|data.get_temp::<egui::Rect>(egui::Id::new(("guild-voice-join",&item.id)))).unwrap().center();
        for pressed in [true,false] {frame(&mut app,&state,pointer(connect,egui::PointerButton::Primary,pressed));}
        let sent:Vec<_>=std::iter::from_fn(||actions.try_recv().ok()).collect();
        assert_eq!(sent.iter().map(|action|action.kind.as_str()).collect::<Vec<_>>(),["channel","voice"]);assert_eq!(sent[1].id,"200");
        state.voice_connecting=true;
        state.call_channel_id=item.id.clone();
        for pressed in [true,false] {frame(&mut app,&state,pointer(connect,egui::PointerButton::Primary,pressed));}
        assert!(!std::iter::from_fn(||actions.try_recv().ok()).any(|action|action.kind=="voice"));
        state.call_channel_id="201".into();
        frame(&mut app,&state,vec![]);
        for pressed in [true,false] {frame(&mut app,&state,pointer(connect,egui::PointerButton::Primary,pressed));}
        assert!(std::iter::from_fn(||actions.try_recv().ok()).any(|action|action.kind=="voice"),"A different active call must allow an explicit switch");
    }
    #[test]
    fn guild_voice_children_expand_move_and_release_cached_sidebar_space() {
        let (mut app,mut actions)=harness();let ctx=app.ctx.clone();let mut state=state();
        state.selected_guild_id="500".into();
        state.channels=vec![NavItem{id:"200".into(),kind:"voice".into(),name:"Voice A".into(),..Default::default()},
            NavItem{id:"201".into(),kind:"voice".into(),name:"Voice B".into(),..Default::default()}];
        let draw=|app:&mut NotDiscordUi,state:&AppSnapshot|ctx.run(egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1200.,800.))),..Default::default()},|ctx|app.draw_shell(ctx,state));
        for _ in 0..3 {draw(&mut app,&state);}
        let base=app.nav_heights["200"].1;
        state.guild_voice_members.push(notdiscord_core::guild_settings::GuildVoiceMember{guild_id:"500".into(),channel_id:"200".into(),nickname:"Servidor".into(),user:Person{id:"2".into(),display_name:"Global".into(),username:"Account".into(),..Default::default()},..Default::default()});
        let output=draw(&mut app,&state);let first=text(&output,"Servidor").unwrap();
        assert!(app.nav_heights["200"].1>=base+31.);
        state.guild_voice_members[0].channel_id="201".into();
        let output=draw(&mut app,&state);
        assert!((app.nav_heights["200"].1-base).abs()<0.1);
        assert!(text(&output,"Servidor").unwrap().y>first.y);
        state.guild_voice_members.clear();
        let output=draw(&mut app,&state);
        assert!(text(&output,"Servidor").is_none());
        assert!((app.nav_heights["201"].1-base).abs()<0.1);
        assert!(actions.try_recv().is_err());
    }
    fn header_frame(
        app: &mut NotDiscordUi,
        state: &AppSnapshot,
        events: Vec<egui::Event>,
    ) -> egui::FullOutput {
        let ctx = app.ctx.clone();
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1200., 500.),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.draw_header(ui, state));
            },
        )
    }
    #[test]
    fn shell_reflows_at_the_navigation_and_profile_breakpoints() {
        let (mut app, _) = harness();
        let ctx = app.ctx.clone();
        let mut state = state();
        state.view = "chat".into();
        state.selected_channel_kind = "dm".into();
        state.selected_channel_id = "200".into();
        app.prefs.show_dm_profile = true;
        for width in [760., 839., 840., 1199., 1200., 1280.] {
            for _ in 0..2 {
                let _ = ctx.run(egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(width, 800.))),
                    ..Default::default()
                }, |ctx| app.draw_shell(ctx, &state));
            }
            let (rail, header, navigation, profile) = ctx.data(|data| {
                data.get_temp::<(egui::Rect, egui::Rect, Option<egui::Rect>, Option<f32>)>(egui::Id::new("shell-layout"))
            }).unwrap();
            assert_eq!(rail.width(), 72., "{width}: {rail:?}");
            assert_eq!(rail.top(), 32., "{width}: {rail:?}");
            assert_eq!(header.height(), 56., "{width}: {header:?}");
            assert_eq!(navigation.is_some(), width >= 840.);
            if let Some(navigation) = navigation {
                assert_eq!(navigation.width(), 272., "{width}: {navigation:?}");
            }
            assert_eq!(profile.is_some(), width >= 1200.);
            if let Some(left) = profile {
                assert_eq!(width - left, 248.);
            }
        }
    }

    #[test]
    fn desktop_shell_keeps_navigation_and_chat_headers_separate_when_reflowing() {
        let (mut app, _) = harness();
        app.prefs.discord_layout = true;
        let ctx = app.ctx.clone();
        let mut state = state();
        state.view = "chat".into();
        state.selected_channel_kind = "dm".into();
        state.selected_channel_id = "200".into();
        app.prefs.show_dm_profile = true;
        for width in [680., 760., 1095., 1096., 1280.] {
            for _ in 0..2 {
                let _ = ctx.run(egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(width, 800.))),
                    ..Default::default()
                }, |ctx| app.draw_shell(ctx, &state));
            }
            let (rail, header, navigation, profile) = ctx.data(|data| {
                data.get_temp::<(egui::Rect, egui::Rect, Option<egui::Rect>, Option<f32>)>(egui::Id::new("shell-layout"))
            }).unwrap();
            assert_eq!(rail.width(), 64., "{width}: {rail:?}");
            assert_eq!(rail.top(), 40., "{width}: {rail:?}");
            assert_eq!(header.height(), 48., "{width}: {header:?}");
            assert_eq!(navigation.is_some(), width >= 760.);
            if let Some(navigation) = navigation {
                assert_eq!(navigation.width(), 240., "{width}: {navigation:?}");
                assert_eq!(navigation.top(), header.top(), "{width}: {navigation:?}");
                assert_eq!(navigation.right(), header.left(), "{width}: {header:?}");
            }
            assert_eq!(profile.is_some(), width >= 1096.);
            if let Some(left) = profile {
                assert_eq!(width - left, 224.);
            }
        }
    }

    #[test]
    fn desktop_guild_header_opens_the_same_server_actions_as_the_rail() {
        let (mut app, mut commands) = harness();
        app.prefs.discord_layout = true;
        let mut state = state();
        state.selected_guild_id = "42".into();
        state.guilds = vec![NavItem {
            id: "42".into(),
            name: "Servidor de prueba".into(),
            kind: "guild".into(),
            ..Default::default()
        }];
        let ctx = app.ctx.clone();
        let draw = |app: &mut NotDiscordUi, events| {
            ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1200., 800.))),
                events,
                ..Default::default()
            }, |ctx| app.draw_shell(ctx, &state))
        };
        let _ = draw(&mut app, vec![]);
        let _ = draw(&mut app, vec![]);
        let header = egui::pos2(165., 63.);
        let _ = draw(&mut app, pointer(header, egui::PointerButton::Primary, true));
        let _ = draw(&mut app, pointer(header, egui::PointerButton::Primary, false));
        let output = draw(&mut app, vec![]);
        let mark_read = text(&output, "Marcar como leído").expect("menú del encabezado del servidor");
        let _ = draw(&mut app, pointer(mark_read, egui::PointerButton::Primary, true));
        let _ = draw(&mut app, pointer(mark_read, egui::PointerButton::Primary, false));
        let action = commands.try_recv().expect("acción del menú de servidor");
        assert_eq!(action.kind, "guild-mark-read");
        assert_eq!(action.id, "42");
    }

    #[test]
    fn desktop_quick_search_filters_conversations_and_enter_navigates() {
        let (mut app, mut commands) = harness();
        app.prefs.discord_layout = true;
        let mut state = state();
        state.direct_messages = [("51", "Primer mensaje"), ("52", "Grupo de diseño")]
            .into_iter()
            .map(|(id, name)| NavItem {
                id: id.into(),
                name: name.into(),
                kind: "group".into(),
                ..Default::default()
            })
            .collect();
        let ctx = app.ctx.clone();
        let draw = |app: &mut NotDiscordUi, events| {
            ctx.run(egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1200., 800.))),
                events,
                ..Default::default()
            }, |ctx| app.draw_shell(ctx, &state))
        };
        let _ = draw(&mut app, vec![]);
        let _ = draw(&mut app, vec![]);
        let search_button = egui::pos2(165., 63.);
        let _ = draw(&mut app, pointer(search_button, egui::PointerButton::Primary, true));
        let _ = draw(&mut app, pointer(search_button, egui::PointerButton::Primary, false));
        let _ = draw(&mut app, vec![egui::Event::Text("DISEÑO".into())]);
        let _ = draw(&mut app, vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: Some(egui::Key::Enter),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        let action = commands.try_recv().expect("seleccionar el resultado filtrado");
        assert_eq!(action.kind, "channel");
        assert_eq!(action.id, "52");
    }

    #[test]
    fn header_sidebars_toggle_independently_and_persist_across_conversations() {
        let (mut app, _) = harness();
        let mut state = state();
        state.view = "chat".into();
        state.selected_channel_id = "200".into();
        state.selected_channel_kind = "dm".into();
        app.prefs.show_dm_profile = false;
        assert!(app.prefs.show_group_members);
        assert!(app.prefs.show_server_members);
        for kind in ["dm", "group", "server"] {
            state.selected_channel_kind = if kind == "server" { "text" } else { kind }.into();
            state.selected_guild_id = if kind == "server" { "10" } else { "" }.into();
            state.channel_access = ChannelAccess::private();
            header_frame(&mut app, &state, vec![]);
            header_frame(&mut app, &state, vec![]);
            let position = app.ctx.data(|data| data.get_temp::<egui::Rect>(egui::Id::new("header-members-control")))
                .expect("header members control").center();
            for pressed in [true, false] {
                header_frame(
                    &mut app,
                    &state,
                    pointer(position, egui::PointerButton::Primary, pressed),
                );
            }
        }
        assert!(app.prefs.show_dm_profile);
        assert!(!app.prefs.show_group_members);
        assert!(!app.prefs.show_server_members);
        let saved = Preferences::load(&app.data_dir);
        assert!(saved.show_dm_profile);
        assert!(!saved.show_group_members);
        assert!(!saved.show_server_members);
        state.selected_channel_id = "201".into();
        state.selected_guild_id.clear();
        state.selected_channel_kind = "dm".into();
        header_frame(&mut app, &state, vec![]);
        assert!(app.prefs.show_dm_profile);
        let _ = std::fs::remove_file(app.data_dir.join("ui-settings.json"));
        let _ = std::fs::remove_dir(&app.data_dir);
    }
    #[test]
    fn dm_sidebar_uses_real_identity_requests_once_and_preserves_the_full_profile_view() {
        let (mut app, mut commands) = harness();
        let mut state = state();
        state.view = "chat".into();
        state.selected_channel_id = "200".into();
        state.selected_channel_kind = "dm".into();
        state.direct_messages = vec![NavItem {
            id: "200".into(),
            kind: "dm".into(),
            name: "Real display".into(),
            recipient_id: "100".into(),
            ..Default::default()
        }];
        state.profile_user = Some(Person {
            id: "999".into(),
            name: "Separate full profile".into(),
            ..Default::default()
        });
        let ctx = app.ctx.clone();
        let draw = |app: &mut NotDiscordUi| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(222., 600.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.draw_dm_sidebar(ui, &state));
                },
            )
        };
        let first = draw(&mut app);
        assert!(text(&first, "Real display").is_some());
        let action = commands.try_recv().unwrap();
        assert_eq!(
            (
                action.kind.as_str(),
                action.id.as_str(),
                action.channel_id.as_str()
            ),
            ("dm-sidebar-profile", "100", "200")
        );
        draw(&mut app);
        assert!(commands.try_recv().is_err());
        app.dm_sidebar_loading = false;
        app.dm_sidebar_profile = Some(ProfileDetails {
            user: Person {
                id: "100".into(),
                name: "Real display".into(),
                username: "realuser".into(),
                ..Default::default()
            },
            bio: "Actual profile bio".into(),
            ..Default::default()
        });
        let loaded = draw(&mut app);
        assert!(text(&loaded, "@realuser").is_some());
        assert!(text(&loaded, "Actual profile bio").is_some());
        assert_eq!(state.profile_user.as_ref().unwrap().id, "999");
        assert_eq!(state.view, "chat");
        assert_eq!(app.dm_sidebar_profile.as_ref().unwrap().user.id, "100");
        assert!(commands.try_recv().is_err());
    }
    #[test]
    fn profile_banners_use_visible_center_crops_and_open_the_existing_viewer() {
        let (mut app, mut actions) = harness();
        let ctx = app.ctx.clone();
        let person = Person { id: "100".into(), name: "Synthetic profile".into(), ..Default::default() };
        let details = ProfileDetails {
            user: person.clone(),
            banner_hash: Some("0123456789abcdef0123456789abcdef".into()),
            ..Default::default()
        };
        let state = AppSnapshot {
            view: "profile".into(),
            selected_channel_id: "200".into(),
            direct_messages: vec![NavItem {
                id: "200".into(), kind: "dm".into(), recipient_id: person.id.clone(), ..Default::default()
            }],
            profile_user: Some(person.clone()),
            profile_details: Some(details.clone()),
            ..Default::default()
        };
        app.dm_sidebar_user_id = person.id;
        app.dm_sidebar_profile = Some(details.clone());
        for (sidebar, width, side) in [(true, 248., 256), (false, 620., 512)] {
            app.prefs.lightweight_appearance = sidebar;
            let url = details.banner_url("", side).unwrap();
            let texture = app.pictures.seed_sized_fixture(&ctx, &url, side);
            let frame = |app: &mut NotDiscordUi, events, clipped| {
                ctx.run(egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 600.))),
                    events,
                    ..Default::default()
                }, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        if clipped { ui.add_space(650.); }
                        if sidebar { app.draw_dm_sidebar(ui, &state); }
                        else { app.draw_profile(ui, &state); }
                    });
                })
            };
            for _ in 0..4 { frame(&mut app, vec![], false); }
            let output = frame(&mut app, vec![], false);
            let mesh = output.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Mesh(mesh) if mesh.texture_id == texture => Some(mesh),
                _ => None,
            }).expect("each profile surface uses its selected preview texture");
            let bounds = mesh.calc_bounds();
            let uv = egui::Rect::from_points(&mesh.vertices.iter().map(|vertex| vertex.uv).collect::<Vec<_>>());
            assert!((uv.center() - egui::pos2(0.5, 0.5)).length() < 0.01);
            assert!((uv.width() - 1.).abs() < 0.01);
            assert!((uv.height() - bounds.height() / bounds.width()).abs() < 0.01);
            let expand_target = || ctx.data(|data| {
                data.get_temp::<(egui::Rect, bool, bool)>(egui::Id::new("profile-banner-expand-test"))
                    .expect("the visible banner exposes an expand button")
            });
            let (hit_rect, enabled, _) = expand_target();
            assert!(enabled && hit_rect.is_positive(), "expand clipped or disabled (sidebar={sidebar} enabled={enabled} bounds={bounds:?} hit={hit_rect:?})");
            let expand = hit_rect.center();
            assert!(bounds.contains(expand));
            frame(&mut app, vec![egui::Event::PointerMoved(expand)], false);
            assert!(expand_target().2, "the expand button must receive hover (sidebar = {sidebar})");
            for pressed in [true, false] {
                frame(&mut app, pointer(expand, egui::PointerButton::Primary, pressed), false);
            }
            let viewer = app.viewer.take().unwrap_or_else(|| panic!("expand must open the viewer (sidebar = {sidebar})"));
            assert_eq!(viewer.url, details.banner_url("", 2048).unwrap());
            let clipped = frame(&mut app, vec![], true);
            assert!(clipped.shapes.iter().all(|shape| {
                !matches!(&shape.shape, egui::Shape::Mesh(mesh) if mesh.texture_id == texture)
            }));
        }
        assert_eq!(app.pictures.pending_fixture_requests(), 0);
        assert!(actions.try_recv().is_err());
    }
    fn harness() -> (NotDiscordUi, tokio::sync::mpsc::UnboundedReceiver<UiAction>) {
        let (commands, received) = tokio::sync::mpsc::unbounded_channel();
        let (_, updates) = std::sync::mpsc::channel();
        let mut app = NotDiscordUi::from_context(
            &egui::Context::default(),
            std::env::temp_dir().join(format!("notdiscord-shell-test-{}", uuid::Uuid::new_v4())),
            commands,
            updates,
        );
        app.prefs.discord_layout = false;
        (app, received)
    }
    fn state() -> AppSnapshot {
        AppSnapshot {
            signed_in: true,
            current_user: Some(Person {
                id: "self".into(),
                name: "Yo".into(),
                ..Default::default()
            }),
            view: "friends".into(),
            relationships: vec![Relationship {
                user: Person {
                    id: "person".into(),
                    name: "Persona de prueba".into(),
                    username: "persona".into(),
                    ..Default::default()
                },
                kind: 1,
                ..Default::default()
            }],
            ..AppSnapshot::welcome()
        }
    }
    fn frame(
        app: &mut NotDiscordUi,
        state: &AppSnapshot,
        events: Vec<egui::Event>,
        time: f64,
        members: bool,
    ) -> egui::FullOutput {
        let ctx = app.ctx.clone();
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(600., 400.),
                )),
                events,
                time: Some(time),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    if members {
                        app.draw_members(ui, state)
                    } else {
                        app.draw_people(ui, state)
                    }
                });
            },
        )
    }
    fn shape_text(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(text) if text.galley.job.text == label => {
                Some(text.pos + text.galley.size() / 2.)
            }
            egui::Shape::Vec(children) => {
                children.iter().find_map(|shape| shape_text(shape, label))
            }
            _ => None,
        }
    }
    fn text(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
        output
            .shapes
            .iter()
            .find_map(|shape| shape_text(&shape.shape, label))
    }
    fn pointer(
        position: egui::Pos2,
        button: egui::PointerButton,
        pressed: bool,
    ) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(position),
            egui::Event::PointerButton {
                pos: position,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    }
    #[test]
    fn friend_message_button_responds_at_the_right_edge() {
        let (mut app, mut commands) = harness();
        let mut state = state();
        // The default filter lists connected friends only.
        state.user_presences.insert("person".into(), UserPresence { status: "online".into(), ..Default::default() });
        let _ = frame(&mut app, &state, vec![], 0., false);
        let output = frame(&mut app, &state, vec![], 0.1, false);
        let position = text(&output, "Mensaje").expect("botón Mensaje visible");
        assert!(position.x > 400.);
        let _ = frame(
            &mut app,
            &state,
            pointer(position, egui::PointerButton::Primary, true),
            0.2,
            false,
        );
        let _ = frame(
            &mut app,
            &state,
            pointer(position, egui::PointerButton::Primary, false),
            0.3,
            false,
        );
        let action = commands.try_recv().expect("Mensaje debe emitir open-dm");
        assert_eq!(action.kind, "open-dm");
        assert_eq!(action.id, "person");
        assert!(commands.try_recv().is_err());
    }
    #[test]
    fn member_context_menu_opens_on_the_empty_right_side_of_the_row() {
        let (mut app, mut commands) = harness();
        let mut state = state();
        state.selected_channel_kind = "group".into();
        state.group_members = vec![ChannelMember {
            user: Person {
                id: "stranger".into(),
                name: "Miembro de prueba".into(),
                username: "miembro".into(),
                ..Default::default()
            },
            presence: "online".into(),
            ..Default::default()
        }];
        let _ = frame(&mut app, &state, vec![], 0., true);
        let output = frame(&mut app, &state, vec![], 0.1, true);
        let title = text(&output, "Miembro de prueba").expect("fila de miembro visible");
        let position = egui::pos2(560., title.y + 10.);
        let _ = frame(
            &mut app,
            &state,
            pointer(position, egui::PointerButton::Secondary, true),
            0.2,
            true,
        );
        let _ = frame(
            &mut app,
            &state,
            pointer(position, egui::PointerButton::Secondary, false),
            0.3,
            true,
        );
        let output = frame(&mut app, &state, vec![], 0.5, true);
        assert!(text(&output, "Ver perfil").is_some());
        assert!(text(&output, "Enviar mensaje").is_some());
        assert!(text(&output, "Añadir amigo").is_some());
        assert!(commands.try_recv().is_err());
    }
    #[test]
    fn private_sections_match_call_pin_and_recent_priority_without_duplicates() {
        let mut state = state();
        state.direct_messages = vec![
            NavItem {
                id: "recent".into(),
                ..Default::default()
            },
            NavItem {
                id: "pinned".into(),
                is_pinned: true,
                ..Default::default()
            },
            NavItem {
                id: "call".into(),
                is_pinned: true,
                has_active_call: true,
                ..Default::default()
            },
        ];
        let rows = navigation_rows(&state);
        let labels = rows
            .into_iter()
            .map(|row| match row {
                NavigationRow::Section(label) => label.to_string(),
                NavigationRow::Item(item) => item.id.clone(),
            })
            .collect::<Vec<_>>();
        assert_eq!(
            labels,
            [
                "LLAMADAS",
                "call",
                "FIJADOS",
                "pinned",
                "CONVERSACIONES",
                "recent"
            ]
        );
    }
    #[test]
    fn member_role_headers_are_independent_rows_and_offline_members_keep_their_group() {
        let mut state = state();
        state.selected_guild_id = "guild".into();
        state.guild_roles = vec![GuildRole {
            id: "role".into(),
            name: "Equipo".into(),
            color: 0x23a55a,
            ..Default::default()
        }];
        let members = vec![
            ChannelMember {
                user: Person {
                    id: "one".into(),
                    ..Default::default()
                },
                presence: "online".into(),
                hoist_role_id: "role".into(),
                ..Default::default()
            },
            ChannelMember {
                user: Person {
                    id: "two".into(),
                    ..Default::default()
                },
                presence: "offline".into(),
                hoist_role_id: "role".into(),
                ..Default::default()
            },
        ];
        let rows = member_rows(&state, &members);
        assert_eq!(rows.len(), 4);
        assert!(matches!(&rows[0],MemberListRow::Section{label,..}if label=="EQUIPO — 1"));
        assert!(matches!(&rows[2],MemberListRow::Section{label,..}if label=="DESCONECTADOS — 1"));
    }
    #[test]
    fn online_filter_contains_online_idle_dnd_and_searches_both_names() {
        let mut state = state();
        state.relationships.clear();
        for (id, status, display, username) in [
            ("on", "online", "Pantalla Clara", "nombre.on"),
            ("idle", "idle", "Persona ausente", "nombre.idle"),
            ("dnd", "dnd", "Persona ocupada", "nombre.dnd"),
            ("off", "offline", "Pantalla Oscura", "nombre.off"),
            ("unknown", "", "Desconocida", "sin.estado"),
        ] {
            state.relationships.push(Relationship {
                kind: 1,
                user: Person {
                    id: id.into(),
                    name: display.into(),
                    display_name: display.into(),
                    username: username.into(),
                    ..Default::default()
                },
                ..Default::default()
            });
            state.user_presences.insert(
                id.into(),
                UserPresence {
                    status: status.into(),
                    ..Default::default()
                },
            );
        }
        let ids = |filter: FriendsFilter| {
            friends_visible(&state, &filter)
                .into_iter()
                .map(|relation| relation.user.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(FriendsFilter {
                online_only: true,
                ..Default::default()
            }),
            ["on", "idle", "dnd"]
        );
        assert_eq!(
            ids(FriendsFilter {
                online_only: true,
                query: "PANTALLA CLARA".into()
            }),
            ["on"]
        );
        assert_eq!(
            ids(FriendsFilter {
                online_only: true,
                query: "@nombre.idle".into()
            }),
            ["idle"]
        );
        assert!(
            ids(FriendsFilter {
                online_only: true,
                query: "nombre.off".into()
            })
            .is_empty()
        );
        assert_eq!(
            ids(FriendsFilter {
                online_only: false,
                query: "nombre.off".into()
            }),
            ["off"]
        );
        assert_eq!(ids(FriendsFilter::default()).len(), 3);
    }
    #[test]
    fn friends_filter_buttons_and_search_work_together_through_input_events() {
        let (mut app, mut commands) = harness();
        let mut state = state();
        state.relationships.push(Relationship {
            kind: 1,
            user: Person {
                id: "offline".into(),
                name: "Amigo desconectado".into(),
                display_name: "Nombre visible".into(),
                username: "usuario.off".into(),
                ..Default::default()
            },
            ..Default::default()
        });
        state.user_presences.insert(
            "person".into(),
            UserPresence {
                status: "online".into(),
                ..Default::default()
            },
        );
        state.user_presences.insert(
            "offline".into(),
            UserPresence {
                status: "offline".into(),
                ..Default::default()
            },
        );
        let _ = frame(&mut app, &state, vec![], 0., false);
        let output = frame(&mut app, &state, vec![], 0.1, false);
        let connected = text(&output, "Conectados").unwrap();
        let _ = frame(
            &mut app,
            &state,
            pointer(connected, egui::PointerButton::Primary, true),
            0.2,
            false,
        );
        let _ = frame(
            &mut app,
            &state,
            pointer(connected, egui::PointerButton::Primary, false),
            0.3,
            false,
        );
        let output = frame(&mut app, &state, vec![], 0.4, false);
        assert!(text(&output, "Persona de prueba").is_some());
        assert!(text(&output, "Amigo desconectado").is_none());
        let filter_id = egui::Id::new(("friends-filter", "self"));
        app.ctx
            .memory_mut(|memory| memory.request_focus(filter_id.with("search")));
        let _ = frame(
            &mut app,
            &state,
            vec![egui::Event::Text("usuario.off".into())],
            0.5,
            false,
        );
        let output = frame(&mut app, &state, vec![], 0.6, false);
        assert!(text(&output, "CONECTADOS — 0").is_some());
        let all = text(&output, "Todos").unwrap();
        let _ = frame(
            &mut app,
            &state,
            pointer(all, egui::PointerButton::Primary, true),
            0.7,
            false,
        );
        let _ = frame(
            &mut app,
            &state,
            pointer(all, egui::PointerButton::Primary, false),
            0.8,
            false,
        );
        let output = frame(&mut app, &state, vec![], 0.9, false);
        assert!(text(&output, "Amigo desconectado").is_some());
        assert!(text(&output, "Persona de prueba").is_none());
        assert!(commands.try_recv().is_err());
    }
    #[test]
    fn message_search_is_absent_in_non_chat_sections() {
        let (mut app, _) = harness();
        let mut state = state();
        state.selected_channel_id = "known-chat".into();
        let ctx = app.ctx.clone();
        for view in ["friends", "requests", "profile", "welcome"] {
            state.view = view.into();
            app.search_open = true;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000., 700.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.draw_header(ui, &state));
                },
            );
            assert!(!app.search_rect.is_positive(), "{view}");
            assert!(!app.search_open);
        }
        state.view = "chat".into();
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000., 700.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.draw_header(ui, &state));
            },
        );
        assert!(app.search_rect.is_positive());
    }
    #[test]
    fn conversation_context_menu_does_not_navigate() {
        let (mut app, mut commands) = harness();
        let mut state = state();
        state.selected_channel_id = "original".into();
        let item = NavItem {
            id: "target".into(),
            kind: "dm".into(),
            name: "Conversación destino".into(),
            recipient_id: "person".into(),
            ..Default::default()
        };
        let ctx = app.ctx.clone();
        let mut draw = |events, time| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(600., 600.),
                    )),
                    events,
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| app.nav_row(ui, &item, &state));
                },
            )
        };
        let _ = draw(vec![], 0.);
        let _ = draw(vec![], 0.1);
        let position = egui::pos2(560., 35.);
        let _ = draw(pointer(position, egui::PointerButton::Secondary, true), 0.2);
        let _ = draw(
            pointer(position, egui::PointerButton::Secondary, false),
            0.3,
        );
        let output = draw(vec![], 0.5);
        assert!(text(&output, "Abrir conversación").is_some());
        let pin = text(&output, "Fijar conversación").unwrap();
        assert!(commands.try_recv().is_err());
        let _ = draw(pointer(pin, egui::PointerButton::Primary, true), 0.6);
        let _ = draw(pointer(pin, egui::PointerButton::Primary, false), 0.7);
        let action = commands.try_recv().unwrap();
        assert_eq!(action.kind, "pin-dm");
        assert_eq!(action.id, "target");
        assert!(commands.try_recv().is_err());
    }
    #[test]
    fn disconnected_voice_error_remains_visible_without_overlapping_sidebars_or_account() {
        fn painted_text(shape: &egui::Shape, label: &str) -> Option<egui::Rect> {
            match shape {
                egui::Shape::Text(text) if text.galley.job.text == label =>
                    Some(egui::Rect::from_min_size(text.pos, text.galley.size())),
                egui::Shape::Vec(children) => children.iter().find_map(|shape| painted_text(shape, label)),
                _ => None,
            }
        }
        let (mut app, mut commands) = harness();
        let ctx = app.ctx.clone();
        let mut state = state();
        state.voice_connected = false;
        state.voice_connecting = false;
        state.voice_error = "UDP_TIMEOUT · sin respuesta del transporte".into();
        for (height, zoom) in [(700., 1.), (500., 1.5), (350., 1.)] {
            ctx.set_zoom_factor(zoom);
            let draw = |app: &mut NotDiscordUi, state: &AppSnapshot, events| {
                ctx.run(egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200., height))),
                    events,
                    ..Default::default()
                }, |ctx| app.draw_shell(ctx, state))
            };
            for _ in 0..3 { draw(&mut app, &state, vec![]); }
            let output = draw(&mut app, &state, vec![]);
            let bounds = |label| output.shapes.iter().find_map(|shape| painted_text(&shape.shape, label)).expect(label);
            let heading = bounds("Error de conexión de voz");
            let detail = bounds(&state.voice_error);
            let name = bounds("Yo");
            let footer = ctx.data(|data| data.get_temp::<egui::Rect>(egui::Id::new("left-footer-rect"))).unwrap();
            assert!(footer.top() >= 0. && footer.bottom() <= height + 1., "{height}: {footer:?}");
            assert!(footer.contains(heading.center()) && footer.intersects(detail));
            assert!(name.top() >= detail.bottom() + 2., "Error must remain above the account: {detail:?} vs {name:?}");
            assert!(text(&output, "Conectando a voz…").is_none());
            assert!(text(&output, "En llamada").is_none());
            for key in ["rail-reserved-rect", "navigation-reserved-rect"] {
                let reserved = ctx.data(|data| data.get_temp::<egui::Rect>(egui::Id::new(key))).unwrap();
                assert!(reserved.bottom() <= footer.top() + 1., "{height}/{key}: {reserved:?} vs {footer:?}");
            }
            assert!(commands.try_recv().is_err(), "Rendering an error must not reconnect automatically");
            let dismiss = text(&output, "Cerrar aviso").unwrap();
            for pressed in [true, false] { draw(&mut app, &state, pointer(dismiss, egui::PointerButton::Primary, pressed)); }
            assert_eq!(commands.try_recv().unwrap().kind, "dismiss-voice-error");
            assert!(commands.try_recv().is_err());
            let unchanged = draw(&mut app, &state, vec![]);
            assert!(text(&unchanged, "Error de conexión de voz").is_some(), "The confirmed snapshot owns the dismissal");
            let previous_top = footer.top();
            state.voice_error.clear();
            for _ in 0..3 { draw(&mut app, &state, vec![]); }
            let cleared = draw(&mut app, &state, vec![]);
            assert!(text(&cleared, "Error de conexión de voz").is_none());
            let footer = ctx.data(|data| data.get_temp::<egui::Rect>(egui::Id::new("left-footer-rect"))).unwrap();
            assert!(footer.top() > previous_top, "Dismissing the error releases reserved navigation space");
            state.voice_error = "UDP_TIMEOUT · sin respuesta del transporte".into();
        }
    }
    #[test]
    fn guild_voice_activity_changes_release_cached_row_height_and_compact_footer_keeps_destination() {
        let(mut app,mut commands)=harness();let ctx=app.ctx.clone();let mut state=state();
        state.selected_guild_id="50".into();state.guilds=vec![NavItem{id:"50".into(),name:"Fixture guild".into(),kind:"guild".into(),..Default::default()}];
        state.channels=vec![NavItem{id:"20".into(),name:"Voice".into(),kind:"voice".into(),..Default::default()},NavItem{id:"21".into(),name:"Below voice".into(),kind:"text".into(),..Default::default()}];
        let player=Person{id:"2".into(),name:"Voice player".into(),..Default::default()};
        state.guild_voice_members=vec![notdiscord_core::guild_settings::GuildVoiceMember{guild_id:"50".into(),channel_id:"20".into(),user:player.clone(),muted:true,..Default::default()}];
        state.user_presences.insert("2".into(),UserPresence{status:"online".into(),activities:vec![PresenceActivity{kind:0,name:"Fixture game".into(),..Default::default()}],..Default::default()});
        state.voice_connected=true;state.call_channel_id="20".into();state.call_guild_id="50".into();state.call_channel_name="Voice".into();state.call_status_label="Conexión cifrada".into();
        state.call_participants=vec![CallParticipant{user:player,..Default::default()}];
        let draw=|app:&mut NotDiscordUi,state:&AppSnapshot,height|ctx.run(egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(1200.,height))),..Default::default()},|ctx|app.draw_shell(ctx,state));
        for _ in 0..3{draw(&mut app,&state,700.);}
        let output=draw(&mut app,&state,700.);assert!(text(&output,"Jugando a Fixture game").is_some());
        let expanded=app.nav_heights["20"].1;let below=text(&output,"Below voice").unwrap().y;
        state.user_presences.get_mut("2").unwrap().activities.clear();
        for _ in 0..3{draw(&mut app,&state,700.);}
        let output=draw(&mut app,&state,700.);assert!(text(&output,"Jugando a Fixture game").is_none());
        assert!(app.nav_heights["20"].1+10.<expanded);assert!(text(&output,"Below voice").unwrap().y+10.<below);
        for _ in 0..3{draw(&mut app,&state,350.);}
        let compact=draw(&mut app,&state,350.);assert!(text(&compact,"Fixture guild / Voice · 1 participante").is_some());
        let footer=ctx.data(|data|data.get_temp::<egui::Rect>(egui::Id::new("left-footer-rect"))).unwrap();
        for key in ["rail-reserved-rect","navigation-reserved-rect"]{let reserved=ctx.data(|data|data.get_temp::<egui::Rect>(egui::Id::new(key))).unwrap();assert!(reserved.bottom()<=footer.top()+1.);}
        assert!(footer.top()>=0.&&footer.bottom()<=351.);
        state.voice_connected=false;state.call_participants.clear();state.guild_voice_members.clear();
        for _ in 0..3{draw(&mut app,&state,700.);}
        let closed=draw(&mut app,&state,700.);assert!(text(&closed,"Fixture guild / Voice · 0 participantes").is_none());
        assert!(commands.try_recv().is_err(),"Rendering live voice/activity updates must not emit call or sound actions");
    }
}
