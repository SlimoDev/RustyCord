//! Shared presentation and editor ranges for people and games. The editor
//! borrows catalog metadata already available to the UI.
use super::*;
use egui::text::{LayoutJob, TextFormat};
use sha2::{Digest, Sha256};
use std::ops::Range;
#[path = "completion.rs"]
pub(super) mod completion;

pub(super) use notdiscord_core::mentions::{broadcast_at, plain_text_at};

pub(super) fn user_tokens() -> &'static regex::Regex {
    static USER: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r"<@!?([0-9]{1,22})>").unwrap());
    &USER
}

pub(super) fn person<'a>(
    id: &str,
    explicit: &'a [Person],
    state: &'a AppSnapshot,
) -> Option<&'a Person> {
    explicit
        .iter()
        .chain(state.guild_members.iter().map(|m| &m.user))
        .chain(state.group_members.iter().map(|m| &m.user))
        .chain(state.search_people.iter())
        .chain(state.current_user.iter())
        .chain(state.profile_user.iter())
        .chain(state.relationships.iter().map(|r| &r.user))
        .find(|person| {
            person.id == id
                && (!person.name.is_empty()
                    || !person.display_name.is_empty()
                    || !person.username.is_empty())
        })
}
pub(super) fn person_name(person: &Person) -> &str {
    [&person.name, &person.display_name, &person.username]
        .into_iter()
        .find(|s| !s.trim().is_empty())
        .map(String::as_str)
        .unwrap_or("Usuario")
}
pub(super) fn name<'a>(id: &str, explicit: &'a [Person], state: &'a AppSnapshot) -> &'a str {
    person(id, explicit, state)
        .map(|person|context_name(person,state))
        .unwrap_or("Usuario")
}
fn context_name<'a>(person:&'a Person,state:&'a AppSnapshot)->&'a str{
    if state.selected_guild_id.is_empty(){person_name(person)}else{state.guild_display_name(person)}
}
pub(super) fn readable(text: &str, explicit: &[Person], state: &AppSnapshot) -> String {
    user_tokens()
        .replace_all(text, |capture: &regex::Captures| {
            let whole = capture.get(0).unwrap();
            if plain_text_at(text, whole.start()) && notdiscord_core::parsing::valid_id(&capture[1])
            {
                format!("@{}", name(&capture[1], explicit, state))
            } else {
                whole.as_str().to_owned()
            }
        })
        .into_owned()
}
pub(super) fn format(size: f32) -> TextFormat {
    TextFormat {
        font_id: egui::FontId::proportional(size),
        color: Color32::from_rgb(230, 237, 255),
        background: Color32::from_rgb(61, 78, 166),
        line_height: Some(size * 1.45),
        ..Default::default()
    }
}
pub(super) fn label(ui: &mut egui::Ui, name: &str, size: f32) -> egui::Response {
    styled_label(ui, name, size, Default::default(), true)
}
pub(super) fn styled_label(ui: &mut egui::Ui, name: &str, size: f32, style: notdiscord_core::markdown::Style, navigable: bool) -> egui::Response {
    let (position, galley, response) = egui::Label::new(
        theme::markdown_text(format!("@{name}"), size, format(size).color, style)
            .background_color(format(size).background),
    )
    .selectable(true)
    .sense(egui::Sense::click_and_drag())
    .layout_in_ui(ui);
    if !super::chat::register_history_label(ui, &response, position, galley.clone()) {
        egui::text_selection::LabelSelectionState::label_text_selection(
            ui,
            &response,
            position,
            galley,
            ui.visuals().text_color(),
            egui::Stroke::NONE,
        );
    }
    // Mention chips already have a background; only bare links receive hover
    // underlining. Explicit Markdown underline in `style` remains content.
    response.on_hover_cursor(if navigable { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Text })
}
pub(super) fn everyone_allowed(state: &AppSnapshot) -> bool {
    notdiscord_core::mentions::everyone_allowed(&state.selected_guild_id, &state.channel_access)
}
pub(super) fn broadcast_note(text: &str, state: &AppSnapshot) -> Option<&'static str> {
    if !notdiscord_core::mentions::has_broadcast(text) {
        return None;
    }
    if state.selected_guild_id.is_empty() {
        Some(
            "@everyone y @here se conservan como texto en MD y grupos; aquí no hay un permiso de servidor que habilite avisos masivos.",
        )
    } else if !everyone_allowed(state) {
        Some(
            "@everyone y @here se enviarán como texto: no tienes un permiso efectivo confirmado para avisar a todo el canal.",
        )
    } else {
        None
    }
}

/// Metadata is evidence of delivery; syntax merely identifies its visible token.
/// A forwarded snapshot, escaped/code token or plain copied name is not a ping.
pub(super) fn highlights_current_user(message: &ChatMessage, state: &AppSnapshot) -> bool {
    if message.forwarded || message.deleted { return false; }
    let Some(current)=state.current_user.as_ref().filter(|person|notdiscord_core::parsing::valid_id(&person.id)) else {return false;};
    if message.mentions_everyone && notdiscord_core::mentions::has_broadcast(&message.content) {return true;}
    message.mentions.iter().any(|person|person.id==current.id)
        && user_tokens().captures_iter(&message.content).any(|capture| {
            let token=capture.get(0).unwrap();
            capture[1]==current.id && plain_text_at(&message.content,token.start())
        })
}

pub(super) fn query(text: &str, cursor: usize) -> Option<(usize, String)> {
    let chars: Vec<char> = text.chars().collect();
    let end = cursor.min(chars.len());
    let start = chars[..end].iter().rposition(|c| *c == '@')?;
    if end - start > 65
        || start > 0
            && !chars[start - 1].is_whitespace()
            && !matches!(chars[start - 1], '(' | '[' | '{' | ',' | ';')
    {
        return None;
    }
    let start_byte = text
        .char_indices()
        .nth(start)
        .map(|(byte, _)| byte)
        .unwrap_or(text.len());
    if !plain_text_at(text, start_byte) {
        return None;
    }
    let query = &chars[start + 1..end];
    if query
        .iter()
        .any(|c| c.is_whitespace() || matches!(c, '<' | '>' | '@'))
    {
        return None;
    }
    Some((start, query.iter().collect()))
}
pub(super) fn choices(query: &str, state: &AppSnapshot, limit: usize) -> Vec<Person> {
    let limit = limit.min(8);
    let query = query.to_lowercase();
    let mut choices = Vec::with_capacity(limit);
    if everyone_allowed(state) {
        for broadcast in ["everyone", "here"] {
            if broadcast.starts_with(&query) && choices.len() < limit {
                choices.push(Person {
                    id: broadcast.into(),
                    name: broadcast.into(),
                    username: broadcast.into(),
                    ..Default::default()
                });
            }
        }
    }
    for person in state
        .search_people
        .iter()
        .chain(state.group_members.iter().map(|m| &m.user))
        .chain(state.current_user.iter())
    {
        if choices.len() >= limit {
            break;
        }
        if notdiscord_core::parsing::valid_id(&person.id)
            && !choices.iter().any(|p| p.id == person.id)
            && (context_name(person,state).to_lowercase().contains(&query)
                || person.username.to_lowercase().contains(&query))
        {
            let mut p = person.clone();
            p.name = context_name(person,state).into();
            choices.push(p);
        }
    }
    choices
}

pub(super) fn insert(draft: &mut Draft, start: usize, end: usize, person: &Person) {
    insert_label(draft, start..end, &person.id, format!("@{}", person_name(person)), MentionKind::Person);
}

pub(super) fn insert_game(draft: &mut Draft, range: Range<usize>, game: &MentionGame) -> Option<usize> {
    let label = game_label(Some(game), true);
    notdiscord_core::parsing::valid_id(&game.id).then_some(())?;
    insert_label(draft, range, &game.id, label.to_owned(), MentionKind::Game { restricted: game.restricted })
}

fn insert_label(draft: &mut Draft, range: Range<usize>, id: &str, label: String, kind: MentionKind) -> Option<usize> {
    let mut chars: Vec<char> = draft.text.chars().collect();
    if range.start > range.end || range.end > chars.len() { return None; }
    let start = range.start;
    let end = start + label.chars().count();
    chars.splice(range, label.chars().chain([' ']));
    let old = std::mem::replace(&mut draft.text, chars.iter().collect());
    adjust(&old, &draft.text, &mut draft.mentions);
    if notdiscord_core::parsing::valid_id(id) { draft.mentions.push(Mention { start, end, id: id.into(), label, kind }); }
    draft.revision += 1;
    Some(end + 1)
}
pub(super) fn adjust(old: &str, new: &str, spans: &mut Vec<Mention>) {
    let a: Vec<char> = old.chars().collect();
    let b: Vec<char> = new.chars().collect();
    let prefix = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
    let suffix = a[prefix..]
        .iter()
        .rev()
        .zip(b[prefix..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let old_end = a.len() - suffix;
    let delta = b.len() as isize - a.len() as isize;
    let inserted = b.len() - prefix - suffix;
    // Most TextEdit updates contain one edit and the prefix/suffix fast path
    // is sufficient. A single frame may also prepend AND append text (or undo
    // several operations): treating that as one replacement discarded intact
    // mentions in its middle. Recover only unchanged, contiguous character
    // runs from a bounded edit script; never reverse-resolve visible names.
    let runs = spans
        .iter()
        .any(|span| span.start < old_end && span.end > prefix)
        .then(|| unchanged_runs(&a, &b))
        .flatten();
    spans.retain_mut(|m| {
        if m.start >= old_end {
            m.start = (m.start as isize + delta).max(0) as usize;
            m.end = (m.end as isize + delta).max(0) as usize;
        } else if m.end <= prefix {
            if prefix == m.end && inserted > 0 {
                let c = b[prefix];
                if !c.is_whitespace() && !is_punctuation(c) {
                    return false;
                }
            }
        } else if let Some((old_start, new_start, _)) = runs.as_ref().and_then(|runs| {
            runs.iter()
                .find(|(start, _, len)| m.start >= *start && m.end <= *start + *len)
        }) {
            let end = new_start + (m.end - old_start);
            // Extending the end of a name with a word character is an edit of
            // that name, even when all its original characters still match.
            let next_unchanged = runs.as_ref().is_some_and(|runs| {
                runs.iter().any(|(start, target, len)| {
                    m.end >= *start && m.end < *start + *len && target + (m.end - start) == end
                })
            });
            if !next_unchanged
                && b.get(end)
                    .is_some_and(|c| !c.is_whitespace() && !is_punctuation(*c))
            {
                return false;
            }
            m.start = new_start + (m.start - old_start);
            m.end = end;
        } else {
            return false;
        }
        b.get(m.start..m.end)
            .is_some_and(|s| s.iter().collect::<String>() == m.label)
    });
}

/// Myers' shortest-edit frontier, with strict transient work/memory limits.
/// Returns the exact matching runs, not guesses based on repeated labels.
fn unchanged_runs(a: &[char], b: &[char]) -> Option<Vec<(usize, usize, usize)>> {
    const MAX_EDITS: usize = 64;
    const MAX_WORK: usize = 1_000_000;
    let offset = MAX_EDITS + 1;
    let mut frontier = vec![-1isize; MAX_EDITS * 2 + 3];
    frontier[offset + 1] = 0;
    let mut trace = Vec::with_capacity(MAX_EDITS + 1);
    let mut work = 0;
    for distance in 0..=MAX_EDITS {
        trace.push(frontier.clone());
        for diagonal in (-(distance as isize)..=distance as isize).step_by(2) {
            let index = (offset as isize + diagonal) as usize;
            let mut x = if diagonal == -(distance as isize)
                || diagonal != distance as isize && frontier[index - 1] < frontier[index + 1]
            {
                frontier[index + 1]
            } else {
                frontier[index - 1] + 1
            };
            let mut y = x - diagonal;
            while x >= 0
                && y >= 0
                && (x as usize) < a.len()
                && (y as usize) < b.len()
                && a[x as usize] == b[y as usize]
            {
                x += 1;
                y += 1;
                work += 1;
                if work > MAX_WORK {
                    return None;
                }
            }
            work += 1;
            if work > MAX_WORK {
                return None;
            }
            frontier[index] = x;
            if x as usize >= a.len() && y as usize >= b.len() {
                let (mut x, mut y) = (a.len() as isize, b.len() as isize);
                let mut runs = Vec::with_capacity(distance + 1);
                for depth in (0..=distance).rev() {
                    let previous = &trace[depth];
                    let diagonal = x - y;
                    let index = (offset as isize + diagonal) as usize;
                    let previous_diagonal = if diagonal == -(depth as isize)
                        || diagonal != depth as isize && previous[index - 1] < previous[index + 1]
                    {
                        diagonal + 1
                    } else {
                        diagonal - 1
                    };
                    let previous_x = previous[(offset as isize + previous_diagonal) as usize];
                    let previous_y = previous_x - previous_diagonal;
                    let len = (x - previous_x).min(y - previous_y).max(0);
                    if len > 0 {
                        runs.push(((x - len) as usize, (y - len) as usize, len as usize));
                    }
                    x = previous_x;
                    y = previous_y;
                }
                return Some(runs);
            }
        }
    }
    None
}
fn is_punctuation(c: char) -> bool {
    static PUNCTUATION: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    PUNCTUATION
        .get_or_init(|| regex::Regex::new(r"^\p{P}$").unwrap())
        .is_match(&c.to_string())
}
pub(super) fn outgoing(draft: &Draft) -> String {
    if draft.mentions.is_empty() { return draft.text.clone(); }
    let indices: Vec<_> = draft.text.char_indices().map(|(byte, _)| byte).chain([draft.text.len()]).collect();
    let mut mentions: Vec<_> = draft.mentions.iter().collect();
    mentions.sort_by_key(|mention| mention.start);
    let mut content = String::with_capacity(draft.text.len());
    let mut copied = 0;
    let mut lexical = notdiscord_core::mentions::PlainTextCursor::default();
    for mention in mentions {
        let (Some(&start), Some(&end)) = (indices.get(mention.start), indices.get(mention.end)) else { continue; };
        if start < copied || draft.text.get(start..end) != Some(mention.label.as_str())
            || !notdiscord_core::parsing::valid_id(&mention.id) { continue; }
        content.push_str(&draft.text[copied..start]);
        if lexical.at(&content, content.len()) {
            content.push_str("<@");
            if matches!(mention.kind, MentionKind::Game { .. }) { content.push('$'); }
            content.push_str(&mention.id);
            content.push('>');
        } else {
            content.push_str(&draft.text[start..end]);
        }
        copied = end;
    }
    content.push_str(&draft.text[copied..]);
    content
}
pub(super) const UNAVAILABLE_GAME: &str = "Juego no disponible";

fn game_label(game: Option<&MentionGame>, may_view_restricted: bool) -> &str {
    game.filter(|game| (!game.restricted || may_view_restricted) && !game.name.trim().is_empty())
        .map_or(UNAVAILABLE_GAME, |game| game.name.as_str())
}

fn reveals_restricted_game(mention: &Mention) -> bool {
    matches!(mention.kind, MentionKind::Game { restricted: true }) && mention.label != UNAVAILABLE_GAME
}

/// Catalog replies can change a label independently of an edit. Remap the
/// actual character ranges as the labels change, including both selection ends.
pub(super) fn refresh_games<'a>(ctx: &egui::Context, editor_id: egui::Id, draft: &mut Draft,
    allow_restricted: bool, game_by_id: impl Fn(&str) -> Option<&'a MentionGame>) -> (bool, bool) {
    let mut changes: Vec<_> = draft.mentions.iter().enumerate().filter_map(|(index, mention)| {
        let MentionKind::Game { restricted } = mention.kind else { return None; };
        let game = game_by_id(&mention.id);
        let restricted = game.map_or(restricted, |game| game.restricted);
        let label = if restricted && !allow_restricted { UNAVAILABLE_GAME }
            else if game.is_some() { game_label(game, allow_restricted) } else { &mention.label };
        let kind = MentionKind::Game { restricted };
        (mention.label != label || mention.kind != kind).then(|| (index, label.to_owned(), kind))
    }).collect();
    if changes.is_empty() { return (false, false); }
    changes.sort_by_key(|(index, ..)| std::cmp::Reverse(draft.mentions[*index].start));
    let mut editor = egui::TextEdit::load_state(ctx, editor_id);
    let mut cursor = editor.as_ref().and_then(|editor| editor.cursor.char_range());
    let mut redacted = false;
    for (index, label, kind) in changes {
        let mention = &draft.mentions[index];
        let (start, end) = (mention.start, mention.end);
        let Some(bytes) = char_byte(&draft.text, start).zip(char_byte(&draft.text, end)).map(|(a,b)| a..b) else { continue; };
        if draft.text.get(bytes.clone()) != Some(mention.label.as_str()) { continue; }
        redacted |= matches!(kind, MentionKind::Game { restricted: true }) && !allow_restricted
            && mention.label != UNAVAILABLE_GAME;
        let new_end = start + label.chars().count();
        let move_cursor = |pos: usize| if pos <= start { pos }
            else if pos >= end { new_end + (pos - end) }
            else { start + (pos - start).min(new_end - start) };
        draft.text.replace_range(bytes, &label);
        for (other_index, other) in draft.mentions.iter_mut().enumerate() {
            if other_index == index {
                other.end = new_end;
                other.label.clone_from(&label);
                other.kind = kind;
            } else if other.start >= end {
                other.start = move_cursor(other.start);
                other.end = move_cursor(other.end);
            }
        }
        if let Some(range) = &mut cursor {
            range.primary.index = move_cursor(range.primary.index);
            range.secondary.index = move_cursor(range.secondary.index);
        }
    }
    if let Some(mut editor) = editor.take() {
        editor.cursor.set_char_range(cursor);
        editor.store(ctx, editor_id);
    }
    (true, redacted)
}

#[derive(Clone, Default)]
pub(super) struct History {
    versions: VecDeque<([u8; 32], Vec<Mention>)>,
    revealed_restricted_game: bool,
}

impl History {
    pub(super) fn remember(&mut self, text: &str, mentions: &[Mention], byte_limit: usize) {
        self.revealed_restricted_game |= mentions.iter().any(reveals_restricted_game);
        let fingerprint = Sha256::digest(text.as_bytes()).into();
        if self.versions.back().is_some_and(|(previous, _)| *previous == fingerprint) { return; }
        self.versions.push_back((fingerprint, mentions.to_vec()));
        while self.versions.len() > 8 || self.versions.len() > 2 && self.bytes() > byte_limit {
            self.versions.pop_front();
        }
    }
    pub(super) fn restore(&self, text: &str) -> Option<Vec<Mention>> {
        let fingerprint: [u8; 32] = Sha256::digest(text.as_bytes()).into();
        self.versions.iter().rev().find(|(previous, _)| *previous == fingerprint).map(|(_, spans)| spans.clone())
    }
    pub(super) fn bytes(&self) -> usize {
        self.versions.iter().map(|(_, spans)| 32 + Self::span_bytes(spans)).sum()
    }
    fn span_bytes(spans: &[Mention]) -> usize {
        spans.iter().map(|span| span.id.len() + span.label.len() + std::mem::size_of_val(span)).sum()
    }
    pub(super) fn reserve(&self, current: &[Mention]) -> usize {
        self.versions.iter().map(|(_, spans)| Self::span_bytes(spans)).chain([Self::span_bytes(current)])
            .max().unwrap_or(0).saturating_mul(2).saturating_add(64).max(128 * 1024)
    }
    pub(super) fn reveals_restricted_game(&self) -> bool {
        self.revealed_restricted_game
    }
    pub(super) fn tracks(&self, draft: &Draft) -> bool {
        !self.versions.is_empty() || draft.mentions.iter().any(|mention| matches!(mention.kind, MentionKind::Game { .. }))
    }
}

#[derive(Default)]
pub(super) struct ComposerHistory(VecDeque<(egui::Id, History)>);

impl ComposerHistory {
    pub(super) fn take(&mut self, editor: egui::Id) -> History {
        self.0.iter().position(|(id, _)| *id == editor).and_then(|index| self.0.remove(index))
            .map_or_else(History::default, |(_, history)| history)
    }
    pub(super) fn store(&mut self, ctx: &egui::Context, editor: egui::Id, history: History) {
        if history.versions.is_empty() { return; }
        if history.bytes() > 64 * 1024 {
            if history.reveals_restricted_game() { clear_undo(ctx, editor); }
            return;
        }
        self.0.push_back((editor, history));
        if self.0.len() > 8 && let Some((id, removed)) = self.0.pop_front() {
            if removed.reveals_restricted_game() { clear_undo(ctx, id); }
        }
    }
    pub(super) fn clear(&mut self, ctx: &egui::Context) {
        for (editor, _) in self.0.drain(..) { clear_undo(ctx, editor); }
    }
}

pub(super) fn clear_undo(ctx: &egui::Context, id: egui::Id) {
    if let Some(mut editor) = egui::TextEdit::load_state(ctx, id) {
        editor.clear_undoer();
        editor.store(ctx, id);
    }
}

pub(super) fn undo_or_redo(ctx: &egui::Context) -> bool {
    ctx.input(|input| input.events.iter().any(|event| matches!(event,
        egui::Event::Key { key: egui::Key::Z | egui::Key::Y, pressed: true, modifiers, .. }
        if (modifiers.command || modifiers.ctrl) && !modifiers.alt)))
}

/// Programmatic insertion happens after TextEdit finishes its own event pass.
/// Feed both states to its undoer so completion is one undoable action.
pub(super) fn record_completion(editor: &mut egui::text_edit::TextEditState, before: &str, after: &str,
    end: usize, fallback_cursor: usize, time: f64) {
    let mut undoer = editor.undoer();
    let previous = editor.cursor.char_range().unwrap_or_else(||
        egui::text::CCursorRange::one(egui::text::CCursor::new(fallback_cursor)));
    let next = (egui::text::CCursorRange::one(egui::text::CCursor::new(end)), after.to_owned());
    undoer.add_undo(&(previous, before.to_owned()));
    undoer.feed_state(time, &next);
    undoer.add_undo(&next);
    editor.set_undoer(undoer);
}

pub(super) fn from_source<'a>(source: &str, explicit: &[Person], state: &AppSnapshot,
    game_by_id: impl Fn(&str) -> Option<&'a MentionGame>) -> Draft {
    let mut draft = Draft::default();
    let mut lexical = notdiscord_core::mentions::PlainTextCursor::default();
    let people = user_tokens().captures_iter(source).filter_map(|capture| {
        let whole = capture.get(0).unwrap();
        let id = capture.get(1).unwrap().as_str();
        (lexical.at(source, whole.start()) && notdiscord_core::parsing::valid_id(id))
            .then_some((whole.range(), id, MentionKind::Person))
    });
    let mut tokens: Vec<_> = people.map(|(range, id, kind)| (range, id.into(), kind,
        format!("@{}", name(id, explicit, state)))).collect();
    if source.contains("<@$") {
        use notdiscord_core::message_atoms::Kind;
        tokens.extend(notdiscord_core::markdown::parse(source).atoms.into_iter().filter_map(|atom| {
            let Kind::Game(id) = atom.kind else { return None; };
            let game = game_by_id(&id);
            let kind = MentionKind::Game { restricted: game.is_some_and(|game| game.restricted) };
            Some((atom.range, id, kind, game_label(game, state.game_mentions_nsfw_allowed).to_owned()))
        }));
    }
    tokens.sort_by_key(|(range, ..)| range.start);
    let mut end = 0;
    let mut position = 0;
    for (range, id, kind, label) in tokens {
        let prefix = &source[end..range.start];
        position += prefix.chars().count();
        draft.text.push_str(prefix);
        let start = position;
        draft.text.push_str(&label);
        position += label.chars().count();
        draft.mentions.push(Mention { start, end: position, id, label, kind });
        end = range.end;
    }
    draft.text.push_str(&source[end..]);
    draft
}

/// Re-resolve intact spans when existing snapshot metadata arrives. No name-
/// based reverse lookup is ever used: two identical names keep separate IDs.
pub(super) fn refresh_names(draft: &mut Draft, explicit: &[Person], state: &AppSnapshot) -> bool {
    let mut changed = false;
    let mut spans: Vec<_> = draft.mentions.iter().filter(|span| span.kind == MentionKind::Person).cloned().collect();
    spans.sort_by_key(|m| std::cmp::Reverse(m.start));
    for span in spans {
        let Some(person) = person(&span.id, explicit, state) else {
            continue;
        };
        let label = format!("@{}", context_name(person,state));
        if label == span.label {
            continue;
        }
        let mut chars: Vec<char> = draft.text.chars().collect();
        if chars
            .get(span.start..span.end)
            .is_none_or(|s| s.iter().collect::<String>() != span.label)
        {
            continue;
        }
        chars.splice(span.start..span.end, label.chars());
        let old = std::mem::replace(&mut draft.text, chars.iter().collect());
        adjust(&old, &draft.text, &mut draft.mentions);
        draft.mentions.push(Mention {
            start: span.start,
            end: span.start + label.chars().count(),
            id: span.id,
            label,
            kind: MentionKind::Person,
        });
        changed = true;
    }
    changed
}

/// TextEdit paints these ranges using the same font, baseline and ink as chat.
/// The editable buffer contains names; span metadata serializes their IDs.
#[cfg(test)]
pub(super) fn editor_job(
    text: &str,
    spans: &[Mention],
    size: f32,
    ink: Color32,
    allow_broadcast: bool,
    wrap_width: f32,
) -> LayoutJob {
    editor_job_impl(None, text, spans, size, ink, allow_broadcast, wrap_width)
}
pub(super) fn editor_job_cached(ctx: &egui::Context, text: &str, spans: &[Mention], size: f32,
    ink: Color32, allow_broadcast: bool, wrap_width: f32) -> LayoutJob {
    editor_job_impl(Some(ctx), text, spans, size, ink, allow_broadcast, wrap_width)
}
fn editor_job_impl(ctx: Option<&egui::Context>, text: &str, spans: &[Mention], size: f32,
    ink: Color32, allow_broadcast: bool, wrap_width: f32) -> LayoutJob {
    let mut ranges: Vec<std::ops::Range<usize>> = spans
        .iter()
        .filter_map(|span| {
            let start = char_byte(text, span.start)?;
            let end = char_byte(text, span.end)?;
            (text.get(start..end) == Some(span.label.as_str())).then_some(start..end)
        })
        .collect();
    if allow_broadcast {
        for (start, _) in text.match_indices('@') {
            for token in ["@everyone", "@here"] {
                let end = start + token.len();
                if text[start..].starts_with(token) && broadcast_at(text, start, end) {
                    ranges.push(start..end);
                }
            }
        }
    }
    ranges.sort_by_key(|range| range.start);
    // Mention display names are metadata atoms, even if a name contains * or
    // _. Mask only the parser's recognition copy with equal-length ASCII; all
    // ranges and all emitted characters still refer to the original buffer.
    let document = ctx.map_or_else(|| std::sync::Arc::new(super::markdown_cache::parse(text, &ranges)),
        |ctx| super::markdown_cache::document(ctx, text, &ranges));
    let plain = theme::markdown_format(Default::default(), size, ink, false);
    let mut base = LayoutJob::default();
    let mut end = 0;
    for block in &document.blocks {
        let content_size = match &block.kind {
            notdiscord_core::markdown::BlockKind::Heading { level } => size * match level { 1 => 1.6, 2 => 1.35, _ => 1.15 },
            notdiscord_core::markdown::BlockKind::Subtext => (size * 0.85).max(11.),
            _ => size,
        };
        for span in &block.spans {
            if span.range.start < end { continue; }
            let Some(value) = text.get(span.range.clone()) else { continue; };
            if span.range.start > end { base.append(&text[end..span.range.start], 0., plain.clone()); }
            base.append(value, 0., theme::markdown_format(span.style, if span.syntax { size } else { content_size }, ink, span.syntax));
            end = span.range.end;
        }
    }
    base.append(&text[end..], 0., plain);
    // Overlay mention colours without replacing the Markdown font or changing
    // a single source character: TextEdit caret/selection offsets stay exact.
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap_width;
    let mut range_index = 0;
    for section in base.sections {
        let mut cursor = section.byte_range.start;
        while cursor < section.byte_range.end {
            while range_index < ranges.len() && ranges[range_index].end <= cursor { range_index += 1; }
            let mention = ranges.get(range_index);
            let highlighted = mention.is_some_and(|range| range.start <= cursor && cursor < range.end);
            let next = mention.map_or(section.byte_range.end, |range|
                if highlighted { range.end.min(section.byte_range.end) } else { range.start.min(section.byte_range.end) });
            if next <= cursor { break; }
            let mut text_format = section.format.clone();
            if highlighted && text_format.font_id.family != egui::FontFamily::Monospace {
                text_format.color = format(size).color;
                text_format.background = format(size).background;
            }
            job.append(&text[cursor..next], 0., text_format);
            cursor = next;
        }
    }
    job
}
fn char_byte(text: &str, index: usize) -> Option<usize> {
    if index == text.chars().count() {
        Some(text.len())
    } else {
        text.char_indices().nth(index).map(|(byte, _)| byte)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn state() -> AppSnapshot {
        AppSnapshot {
            search_people: vec![Person {
                id: "42".into(),
                name: "昵称 Ána".into(),
                ..Default::default()
            }],
            ..Default::default()
        }
    }
    #[test]
    fn editing_display_names_round_trips_ids_even_when_names_collide_or_are_missing() {
        let state = state();
        let source = "Hello <@42> <@!43> <@44>";
        let explicit = [Person {
            id: "43".into(),
            name: "昵称 Ána".into(),
            ..Default::default()
        }];
        let mut draft = from_source(source, &explicit, &state, |_| None);
        assert_eq!(draft.text, "Hello @昵称 Ána @昵称 Ána @Usuario");
        assert_eq!(outgoing(&draft), "Hello <@42> <@43> <@44>");
        let old = draft.text.clone();
        draft.text = format!("前 {old}!");
        adjust(&old, &draft.text, &mut draft.mentions);
        assert_eq!(outgoing(&draft), "前 Hello <@42> <@43> <@44>!");
        let mut newer = state.clone();
        newer.search_people.push(Person {
            id: "44".into(),
            name: "Resolved".into(),
            ..Default::default()
        });
        assert!(refresh_names(&mut draft, &explicit, &newer));
        assert!(draft.text.ends_with("@Resolved!"));
        assert_eq!(outgoing(&draft), "前 Hello <@42> <@43> <@44>!");
        assert!(!refresh_names(&mut draft, &explicit, &newer));
    }
    #[test]
    fn deleting_or_retyping_a_name_does_not_invent_a_mention_from_plain_text() {
        let mut draft = from_source("<@42>", &[], &state(), |_| None);
        let old = draft.text.clone();
        draft.text = "@nickname".into();
        adjust(&old, &draft.text, &mut draft.mentions);
        assert!(draft.mentions.is_empty());
        assert_eq!(outgoing(&draft), "@nickname");
        assert_eq!(
            readable("`<@42>` \\<@42> <@42>", &[], &state()),
            "`<@42>` \\<@42> @昵称 Ána"
        );
    }
    #[test]
    fn server_nicknames_update_mentions_and_intact_drafts_without_changing_target_ids(){
        let mut state=state();state.selected_guild_id="10".into();
        state.search_people[0].display_name="Global".into();state.search_people[0].username="Account".into();
        state.guild_nicknames.insert("42".into(),"Server nickname".into());
        assert_eq!(readable("<@42>",&[],&state),"@Server nickname");
        assert_eq!(choices("server",&state,8)[0].name,"Server nickname");
        let mut draft=from_source("Hi <@42>",&[],&state, |_| None);
        state.guild_nicknames.insert("42".into(),"Updated nickname".into());
        assert!(refresh_names(&mut draft,&[],&state));assert_eq!(draft.text,"Hi @Updated nickname");assert_eq!(outgoing(&draft),"Hi <@42>");
        state.guild_nicknames.insert("42".into(),String::new());assert!(refresh_names(&mut draft,&[],&state));assert_eq!(draft.text,"Hi @Global");assert_eq!(outgoing(&draft),"Hi <@42>");
        state.selected_guild_id.clear();assert_eq!(readable("<@42>",&[],&state),"@昵称 Ána");
    }
    #[test]
    fn several_edits_in_one_update_preserve_only_intact_mentions() {
        let state = state();
        let explicit = [Person {
            id: "43".into(),
            name: "Second".into(),
            ..Default::default()
        }];
        let mut draft = from_source("left <@42> middle <@43> right", &explicit, &state, |_| None);
        let old = draft.text.clone();
        draft.text = format!("前 {}!", old.replace("middle", "between"));
        adjust(&old, &draft.text, &mut draft.mentions);
        assert_eq!(outgoing(&draft), "前 left <@42> between <@43> right!");
        let old = draft.text.clone();
        draft.text = format!("prefix {} suffix", old.replace("@Second", "@SecondX"));
        adjust(&old, &draft.text, &mut draft.mentions);
        assert_eq!(
            outgoing(&draft),
            "prefix 前 left <@42> between @SecondX right! suffix"
        );
        assert_eq!(draft.mentions.len(), 1);
        // Wholesale replacement falls back conservatively after the bounded
        // edit search, rather than retaining IDs by matching visible names.
        let old = draft.text.clone();
        draft.text = "changed ".repeat(4096);
        adjust(&old, &draft.text, &mut draft.mentions);
        assert!(draft.mentions.is_empty());
    }
    #[test]
    fn broadcast_completion_and_editor_highlight_use_the_same_effective_policy() {
        let mut state = state();
        assert!(
            !choices("ever", &state, 8)
                .iter()
                .any(|p| p.id == "everyone")
        );
        state.selected_guild_id = "10".into();
        state.channel_access = ChannelAccess::private();
        state.channel_access.can_mention_everyone = true;
        let everyone = choices("ever", &state, 8).remove(0);
        let mut draft = Draft {
            text: "@ever".into(),
            ..Default::default()
        };
        insert(&mut draft, 0, 5, &everyone);
        assert_eq!(outgoing(&draft), "@everyone ");
        assert!(draft.mentions.is_empty());
        let job = editor_job(
            &draft.text,
            &[],
            17.,
            Color32::WHITE,
            everyone_allowed(&state),
            300.,
        );
        assert!(
            job.sections
                .iter()
                .any(|s| s.format.background != Color32::TRANSPARENT)
        );
        assert!(query("`@ever", 6).is_none());
        assert!(query(r"\@ever", 6).is_none());
        assert_eq!(query("é @ever", 7), Some((2, "ever".into())));
        assert_eq!(choices("", &state, usize::MAX).len(), 3);
    }

    #[test]
    fn game_editor_round_trips_ids_styles_and_literals() {
        let game = MentionGame { id: "12".into(), name: "Élan` _deluxe_".into(), ..Default::default() };
        let source = r"**<@$12>** <@42> `<@$12>` \<@$12> <@$99>";
        let original = from_source(source, &[], &state(), |id| (id == game.id).then_some(&game));
        assert_eq!(original.text, r"**Élan` _deluxe_** @昵称 Ána `<@$12>` \<@$12> Juego no disponible");
        assert_eq!(outgoing(&original), source);
        let job = editor_job(&original.text, &original.mentions, 17., Color32::WHITE, false, 300.);
        assert_eq!(job.text, original.text);
        assert!(job.sections.iter().any(|section| job.text.get(section.byte_range.clone()) == Some(game.name.as_str())
            && section.format.background == format(17.).background));
        let mut draft = original.clone();
        draft.text = original.text.replace("Élan", "Elan");
        adjust(&original.text, &draft.text, &mut draft.mentions);
        assert!(draft.mentions.iter().all(|mention| mention.id != "12"));
    }

    #[test]
    fn restricted_and_unresolved_games_relabel_without_moving_adjacent_selection() {
        let ctx = egui::Context::default();
        let editor = egui::Id::new("game-editor-fixture");
        let game = MentionGame { id: "12".into(), name: "Élan".into(), restricted: true, ..Default::default() };
        let source = "α <@$12> between <@$13> ω";
        let mut state = state();
        state.game_mentions_nsfw_allowed = true;
        let mut draft = from_source(source, &[], &state, |id| (id == game.id).then_some(&game));
        let start = "α Élan ".chars().count();
        let selection = egui::text::CCursorRange::two(egui::text::CCursor::new(start), egui::text::CCursor::new(start + 7));
        let mut editor_state = egui::text_edit::TextEditState::default();
        editor_state.cursor.set_char_range(Some(selection));
        editor_state.store(&ctx, editor);
        let second = MentionGame { id: "13".into(), name: "Adventure".into(), ..Default::default() };
        assert_eq!(refresh_games(&ctx, editor, &mut draft, false, |id| match id {
            "12" => Some(&game), "13" => Some(&second), _ => None,
        }), (true, true));
        assert_eq!(outgoing(&draft), source);
        assert_eq!(draft.text, "α Juego no disponible between Adventure ω");
        let selection = egui::TextEdit::load_state(&ctx, editor).unwrap().cursor.char_range().unwrap();
        assert_eq!(selection.slice_str(&draft.text), "between");
    }
}
