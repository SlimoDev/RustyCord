use super::{member_group, NavigationRow};
use notdiscord_core::models::{AppSnapshot, ChannelMember};
use std::{
    num::NonZeroUsize,
    collections::{HashMap, HashSet},
    mem::size_of,
    ops::Range,
    sync::Arc,
};

// Retain at most one index per visible panel. Bigger snapshots still render
// normally, with a temporary index released after drawing.
const MAX_INDEX_BYTES: usize = 256 * 1024;

#[derive(Default)]
pub(in crate::ui) struct RowCache {
    in_frame: bool,
    density: Option<(bool, bool, bool)>,
    used_navigation: bool,
    used_members: bool,
    navigation: Option<Arc<NavigationIndex>>,
    members: Option<Arc<MemberIndex>>,
}

impl RowCache {
    pub(in crate::ui) fn begin_frame(&mut self, density: (bool, bool, bool)) {
        if self.density != Some(density) {
            *self = Self::default();
            self.density = Some(density);
        }
        self.in_frame = true;
        self.used_navigation = false;
        self.used_members = false;
    }

    pub(in crate::ui) fn end_frame(&mut self) {
        self.in_frame = false;
        if !self.used_navigation {
            self.navigation = None;
        }
        if !self.used_members {
            self.members = None;
        }
    }

    pub(in crate::ui) fn snapshot_changed(&mut self, old: &AppSnapshot, next: &AppSnapshot) {
        let scope_changed = old.signed_in != next.signed_in
            || old.notification_generation != next.notification_generation
            || old.current_user.as_ref().map(|user| &user.id)
                != next.current_user.as_ref().map(|user| &user.id)
            || old.selected_guild_id != next.selected_guild_id
            || old.channel_access != next.channel_access;
        if scope_changed
            || (self.navigation.is_some() && !same_navigation(old, next))
        {
            self.navigation = None;
        }
        if scope_changed
            || (self.members.is_some()
                && (old.selected_channel_id != next.selected_channel_id
                    || old.view != next.view
                    || old.member_context_version != next.member_context_version
                    || old.guild_roles != next.guild_roles
                    || old.guild_member_groups != next.guild_member_groups
                    || (!std::ptr::eq(old.guild_members.as_slice(), next.guild_members.as_slice())
                        && !same_member_order(&old.guild_members, &next.guild_members))))
        {
            self.members = None;
        }
    }

    pub(in crate::ui) fn members_projected(&mut self, previous: &[ChannelMember], state: &AppSnapshot) {
        if self.members.is_some()
            && !std::ptr::eq(previous, state.guild_members.as_slice())
            && !same_member_order(previous, &state.guild_members)
        {
            self.members = None;
        }
    }

    pub(in crate::ui) fn has_members(&self) -> bool {
        self.members.is_some()
    }

    pub(super) fn navigation(&mut self, state: &AppSnapshot) -> Arc<NavigationIndex> {
        if self.in_frame {
            self.used_navigation = true;
            if let Some(index) = &self.navigation {
                return index.clone();
            }
        }
        let index = Arc::new(NavigationIndex::new(state));
        if self.in_frame && index.retained_bytes() <= MAX_INDEX_BYTES {
            self.navigation = Some(index.clone());
        }
        index
    }

    pub(super) fn members(&mut self, state: &AppSnapshot) -> Option<Arc<MemberIndex>> {
        if state.selected_guild_id.is_empty() {
            return None;
        }
        if self.in_frame {
            self.used_members = true;
            if let Some(index) = &self.members {
                return Some(index.clone());
            }
        }
        let index = Arc::new(MemberIndex::new(state));
        if self.in_frame && index.retained_bytes() <= MAX_INDEX_BYTES {
            self.members = Some(index.clone());
        }
        Some(index)
    }
}

fn same_navigation(old: &AppSnapshot, next: &AppSnapshot) -> bool {
    if next.selected_guild_id.is_empty() {
        return old.direct_messages.len() == next.direct_messages.len()
            && old.direct_messages.iter().zip(&next.direct_messages).all(|(a, b)| {
                a.id == b.id && a.is_pinned == b.is_pinned && a.has_active_call == b.has_active_call
            });
    }
    let hide_muted = hide_muted(next);
    hide_muted == self::hide_muted(old)
        && (!hide_muted || old.selected_channel_id == next.selected_channel_id)
        && old.channels.len() == next.channels.len()
        && old.channels.iter().zip(&next.channels).all(|(a, b)| {
            a.id == b.id
                && a.parent_id == b.parent_id
                && a.access == b.access
                && (!hide_muted || a.is_muted == b.is_muted)
        })
}

fn same_member_order(old: &[ChannelMember], next: &[ChannelMember]) -> bool {
    old.len() == next.len()
        && old.iter().zip(next).all(|(a, b)| {
            a.user.id == b.user.id && member_group(a) == member_group(b)
        })
}

fn hide_muted(state: &AppSnapshot) -> bool {
    state.guilds.iter().find(|guild| guild.id == state.selected_guild_id)
        .is_some_and(|guild| guild.guild_notifications.hide_muted_channels)
}

#[derive(Clone, Copy)]
enum NavigationPosition {
    Section(&'static str),
    Item(usize),
}

pub(super) struct NavigationIndex {
    // All guild channels are already in order when the muted filter is off.
    ordered: Option<Vec<NavigationPosition>>,
    parents: Vec<Option<NonZeroUsize>>,
}

impl NavigationIndex {
    pub(super) fn new(state: &AppSnapshot) -> Self {
        if state.selected_guild_id.is_empty() {
            let mut calls = Vec::new();
            let mut pinned = Vec::new();
            let mut recent = Vec::new();
            for (position, item) in state.direct_messages.iter().enumerate() {
                let section = if item.has_active_call {
                    &mut calls
                } else if item.is_pinned {
                    &mut pinned
                } else {
                    &mut recent
                };
                section.push(NavigationPosition::Item(position));
            }
            let mut ordered = Vec::with_capacity(state.direct_messages.len() + 3);
            for (label, positions) in [("LLAMADAS", calls), ("FIJADOS", pinned), ("CONVERSACIONES", recent)] {
                if !positions.is_empty() || label == "CONVERSACIONES" {
                    ordered.push(NavigationPosition::Section(label));
                    ordered.extend(positions);
                }
            }
            return Self { ordered: Some(ordered), parents: Vec::new() };
        }

        let channels = &state.channels;
        let mut first = HashMap::with_capacity(channels.len());
        for (position, item) in channels.iter().enumerate() {
            first.entry(item.id.as_str()).or_insert(position);
        }
        let parents = channels.iter()
            .map(|item| first.get(item.parent_id.as_str()).and_then(|position| NonZeroUsize::new(position + 1)))
            .collect();
        let ordered = hide_muted(state).then(|| {
            // Muted filtering historically used the last occurrence of an id,
            // while category traversal used the first.
            let by_id = channels.iter().map(|item| (item.id.as_str(), item)).collect::<HashMap<_, _>>();
            let mut protected = HashSet::new();
            let mut selected = by_id.get(state.selected_channel_id.as_str()).copied();
            for _ in 0..16 {
                let Some(channel) = selected else { break; };
                protected.insert(channel.id.as_str());
                selected = by_id.get(channel.parent_id.as_str()).copied();
            }
            channels.iter().enumerate()
                .filter(|(_, item)| !super::hidden_muted_channel(item, &by_id, &protected))
                .map(|(position, _)| NavigationPosition::Item(position))
                .collect()
        });
        Self { ordered, parents }
    }

    pub(super) fn rows<'a>(&'a self, state: &'a AppSnapshot) -> impl Iterator<Item = (usize, NavigationRow<'a>)> + 'a {
        let items = if state.selected_guild_id.is_empty() { &state.direct_messages } else { &state.channels };
        let len = self.ordered.as_ref().map_or(items.len(), Vec::len);
        (0..len).map(move |position| {
            match self.ordered.as_ref().map_or(NavigationPosition::Item(position), |rows| rows[position]) {
                NavigationPosition::Section(label) => (position, NavigationRow::Section(label)),
                NavigationPosition::Item(index) => (index, NavigationRow::Item(&items[index])),
            }
        })
    }

    pub(super) fn hidden_by_category(
        &self,
        state: &AppSnapshot,
        collapsed: &HashSet<String>,
        mut position: usize,
    ) -> bool {
        if collapsed.is_empty() || state.selected_guild_id.is_empty() {
            return false;
        }
        for _ in 0..16 {
            if collapsed.contains(&state.channels[position].parent_id) {
                return true;
            }
            let Some(parent) = self.parents[position] else { break; };
            position = parent.get() - 1;
        }
        false
    }

    pub(super) fn retained_bytes(&self) -> usize {
        self.parents.capacity() * size_of::<Option<NonZeroUsize>>()
            + self.ordered.as_ref().map_or(0, |rows| rows.capacity() * size_of::<NavigationPosition>())
    }
}

pub(super) struct MemberSection {
    pub(super) label: String,
    pub(super) color: i32,
    end: usize,
}

pub(super) enum MemberSpan<'a> {
    Section(&'a MemberSection),
    Member(usize),
    Space(f32),
}

pub(super) struct MemberIndex {
    positions: Vec<usize>,
    sections: Vec<MemberSection>,
}

impl MemberIndex {
    pub(super) fn new(state: &AppSnapshot) -> Self {
        let mut indexes = HashMap::new();
        let mut groups: Vec<(&str, Vec<usize>)> = Vec::new();
        for (position, member) in state.guild_members.iter().enumerate() {
            let key = member_group(member);
            let index = *indexes.entry(key).or_insert_with(|| {
                groups.push((key, Vec::new()));
                groups.len() - 1
            });
            groups[index].1.push(position);
        }
        let mut roles = HashMap::new();
        for (position, role) in state.guild_roles.iter().enumerate() {
            roles.entry(role.id.as_str()).or_insert((position, role));
        }
        let mut supplied_groups = HashMap::new();
        for group in &state.guild_member_groups {
            supplied_groups.entry(group.id.as_str()).or_insert(group);
        }
        groups.sort_by_key(|(key, _)| match *key {
            "online" => (1, 0),
            "offline" => (2, 0),
            "unknown" => (3, 0),
            _ => (0, roles.get(key).map_or(usize::MAX, |(index, _)| *index)),
        });
        let mut positions = Vec::with_capacity(state.guild_members.len());
        let mut sections = Vec::with_capacity(groups.len());
        for (key, group) in groups {
            let supplied = supplied_groups.get(key).copied();
            let role = roles.get(key).map(|(_, role)| *role);
            let name = supplied.map(|g| g.name.as_str()).filter(|name| !name.is_empty())
                .or_else(|| role.map(|r| r.name.as_str()))
                .unwrap_or(match key {
                    "online" => "En línea",
                    "offline" => "Desconectados",
                    _ => "Estado no disponible",
                });
            let count = group.len().max(supplied.map_or(0, |g| g.count.max(0) as usize));
            positions.extend(group);
            sections.push(MemberSection {
                label: format!("{} — {}", name.to_uppercase(), count),
                color: role.map(|r| r.color).or_else(|| supplied.map(|g| g.color)).unwrap_or(0),
                end: positions.len(),
            });
        }
        Self { positions, sections }
    }

    pub(super) fn visit<'a>(
        index: Option<&'a Self>,
        member_count: usize,
        member_height: f32,
        section_height: f32,
        view: Range<f32>,
        mut show: impl FnMut(MemberSpan<'a>),
    ) {
        let Some(index) = index else {
            visit_members(0..member_count, member_height, view, show);
            return;
        };
        let mut start = 0;
        let mut y = 0.;
        let mut skipped = 0.;
        for section in &index.sections {
            let rows = &index.positions[start..section.end];
            start = section.end;
            let height = section_height + rows.len() as f32 * member_height;
            if y + height < view.start || y > view.end {
                skipped += height;
            } else {
                if skipped > 0. {
                    show(MemberSpan::Space(skipped));
                    skipped = 0.;
                }
                if y + section_height >= view.start && y <= view.end {
                    show(MemberSpan::Section(section));
                } else {
                    show(MemberSpan::Space(section_height));
                }
                let member_y = y + section_height;
                visit_members(
                    rows.iter().copied(),
                    member_height,
                    (view.start - member_y)..(view.end - member_y),
                    &mut show,
                );
            }
            y += height;
        }
        if skipped > 0. {
            show(MemberSpan::Space(skipped));
        }
    }

    pub(super) fn retained_bytes(&self) -> usize {
        self.positions.capacity() * size_of::<usize>()
            + self.sections.capacity() * size_of::<MemberSection>()
            + self.sections.iter().map(|section| section.label.capacity()).sum::<usize>()
    }
}

fn visit_members<'a>(
    members: impl ExactSizeIterator<Item = usize>,
    height: f32,
    view: Range<f32>,
    mut show: impl FnMut(MemberSpan<'a>),
) {
    let len = members.len();
    let start = ((view.start / height).ceil() - 1.) as usize;
    let end = ((view.end / height).floor() + 1.) as usize;
    let start = start.min(len);
    let end = end.clamp(start, len);
    if start > 0 {
        show(MemberSpan::Space(start as f32 * height));
    }
    members.skip(start).take(end - start).for_each(|member| show(MemberSpan::Member(member)));
    if end < len {
        show(MemberSpan::Space((len - end) as f32 * height));
    }
}


#[cfg(test)]
#[path = "row_index_tests.rs"]
mod tests;
