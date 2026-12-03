use super::*;
use crate::ui::shell::{MemberListRow, member_rows, navigation_rows};
use notdiscord_core::models::{ChannelAccess, GuildMemberGroup, GuildRole, NavItem, Person};
use std::{hint::black_box, time::Instant};

fn guild_fixture(channels: usize, members: usize, roles: usize) -> AppSnapshot {
    let mut state = AppSnapshot {
        signed_in: true,
        current_user: Some(Person { id: "fixture-user".into(), ..Default::default() }),
        notification_generation: 7,
        view: "chat".into(),
        selected_guild_id: "fixture-guild".into(),
        selected_channel_id: "channel-0".into(),
        channel_access: ChannelAccess::private(),
        ..Default::default()
    };
    let mut guild = NavItem { id: state.selected_guild_id.clone(), ..Default::default() };
    guild.guild_notifications.hide_muted_channels = true;
    state.guilds.push(guild);
    for i in 0..4 {
        state.channels.push(NavItem {
            id: format!("category-{i}"),
            is_muted: i == 1,
            kind: "category".into(),
            ..Default::default()
        });
    }
    for i in 0..channels {
        state.channels.push(NavItem {
            id: format!("channel-{i}"),
            parent_id: format!("category-{}", i % 4),
            is_muted: i % 13 == 0,
            kind: "text".into(),
            ..Default::default()
        });
    }
    state.guild_roles = (0..roles).map(|i| GuildRole {
        id: format!("role-{i}"),
        name: format!("Role {i}"),
        color: i as i32 + 1024,
        ..Default::default()
    }).collect();
    state.guild_members = (0..members).map(|i| ChannelMember {
        user: Person { id: format!("member-{i}"), ..Default::default() },
        presence: ["online", "offline", "idle", ""][i % 4].into(),
        hoist_role_id: if i % 9 == 0 { String::new() } else { format!("role-{}", i % roles) },
        ..Default::default()
    }).collect();
    state
}

fn legacy_nav_keys(state: &AppSnapshot) -> Vec<&str> {
    navigation_rows(state).into_iter().map(|row| match row {
        NavigationRow::Section(label) => label,
        NavigationRow::Item(item) => item.id.as_str(),
    }).collect()
}

fn nav_keys<'a>(index: &'a NavigationIndex, state: &'a AppSnapshot) -> Vec<&'a str> {
    index.rows(state).map(|(_, row)| match row {
        NavigationRow::Section(label) => label,
        NavigationRow::Item(item) => item.id.as_str(),
    }).collect()
}

fn visible_member_keys(
    state: &AppSnapshot,
    index: Option<&MemberIndex>,
    member_height: f32,
    section_height: f32,
    view: Range<f32>,
) -> (Vec<(f32, String, i32)>, f32) {
    let members = if state.selected_guild_id.is_empty() { &state.group_members[..] } else { &state.guild_members[..] };
    let mut y = 0.;
    let mut keys = Vec::new();
    MemberIndex::visit(index, members.len(), member_height, section_height, view, |span| {
        match span {
            MemberSpan::Section(section) => {
                keys.push((y, section.label.clone(), section.color));
                y += section_height;
            }
            MemberSpan::Member(position) => {
                keys.push((y, members[position].user.id.clone(), 0));
                y += member_height;
            }
            MemberSpan::Space(height) => y += height,
        }
    });
    (keys, y)
}

fn legacy_member_keys(
    state: &AppSnapshot,
    member_height: f32,
    section_height: f32,
    view: Range<f32>,
) -> (Vec<(f32, String, i32)>, f32) {
    let members = if state.selected_guild_id.is_empty() { &state.group_members[..] } else { &state.guild_members[..] };
    let mut y = 0.;
    let mut keys = Vec::new();
    for row in member_rows(state, members) {
        let height = match row { MemberListRow::Section { .. } => section_height, _ => member_height };
        if y + height >= view.start && y <= view.end {
            keys.push(match row {
                MemberListRow::Section { label, color } => (y, label, color),
                MemberListRow::Member(member) => (y, member.user.id.clone(), 0),
            });
        }
        y += height;
    }
    (keys, y)
}

#[test]
fn indexed_member_viewports_preserve_order_sections_spacers_and_density() {
    let mut state = guild_fixture(24, 300, 17);
    state.guild_members[4].hoist_role_id = "unknown-role".into();
    state.guild_member_groups.push(GuildMemberGroup { id: "role-3".into(), name: "Equipo".into(), count: 50, color: 255 });
    let index = MemberIndex::new(&state);

    for (row, section) in [(64., 38.), (74., 38.), (56., 30.), (54., 30.)] {
        for window in [-64.0..200.0, section..(section + row), 5_000.0..5_575.0, 20_000.0..20_800.0, 50_000.0..51_000.0] {
            assert_eq!(
                visible_member_keys(&state, Some(&index), row, section, window.clone()),
                legacy_member_keys(&state, row, section, window),
            );
        }
    }

    state.selected_guild_id.clear();
    state.group_members = state.guild_members[..30].to_vec();
    assert_eq!(
        visible_member_keys(&state, None, 64., 38., 123.0..401.0),
        legacy_member_keys(&state, 64., 38., 123.0..401.0),
    );
}

#[test]
fn active_cache_preserves_fresh_data_and_releases_changed_panel_scopes() {
    let state = guild_fixture(24, 300, 17);
    let mut cache = RowCache::default();
    let density = (false, false, false);
    cache.begin_frame(density);
    let members = cache.members(&state).unwrap();
    let nav = cache.navigation(&state);
    cache.end_frame();
    assert_eq!(nav_keys(&nav, &state), legacy_nav_keys(&state));

    let mut next = state.clone();
    next.channels[4].name = "Updated row".into();
    next.guild_members[0].user.name = "Updated member".into();
    cache.snapshot_changed(&state, &next);
    cache.begin_frame(density);
    assert!(Arc::ptr_eq(&members, &cache.members(&next).unwrap()));
    assert!(Arc::ptr_eq(&nav, &cache.navigation(&next)));
    assert!(cache.navigation(&next).rows(&next).any(|(_, row)| matches!(row, NavigationRow::Item(item) if item.name == "Updated row")));
    cache.end_frame();

    let mut new_presence = next.clone();
    new_presence.guild_members[0].presence = "offline".into();
    cache.members_projected(&next.guild_members, &new_presence);
    assert!(cache.members.is_none());
    cache.begin_frame(density);
    let regrouped = cache.members(&new_presence).unwrap();
    assert!(!Arc::ptr_eq(&members, &regrouped));
    cache.navigation(&new_presence);
    cache.end_frame();

    let mut reordered = new_presence.clone();
    reordered.guild_roles.reverse();
    reordered.channels.swap(4, 6);
    cache.snapshot_changed(&new_presence, &reordered);
    assert!(cache.members.is_none());
    assert!(cache.navigation.is_none());
    cache.begin_frame(density);
    assert_eq!(nav_keys(&cache.navigation(&reordered), &reordered), legacy_nav_keys(&reordered));
    cache.members(&reordered);
    cache.end_frame();

    let mut revoked = reordered.clone();
    revoked.channel_access.can_view_members = false;
    cache.snapshot_changed(&reordered, &revoked);
    assert!(cache.members.is_none());
    assert!(cache.navigation.is_none());

    cache.begin_frame(density);
    cache.navigation(&reordered);
    cache.members(&reordered);
    cache.end_frame();
    cache.begin_frame((true, false, true));
    assert!(cache.navigation.is_none());
    assert!(cache.members.is_none());
    cache.navigation(&reordered);
    cache.members(&reordered);
    cache.end_frame();
    let mut other = reordered.clone();
    other.notification_generation += 1;
    cache.snapshot_changed(&reordered, &other);
    assert!(cache.navigation.is_none());
    assert!(cache.members.is_none());

    cache.begin_frame(density);
    cache.navigation(&other);
    cache.members(&other);
    cache.end_frame();
    cache.begin_frame(density);
    cache.navigation(&other);
    cache.end_frame();
    assert!(cache.navigation.is_some());
    assert!(cache.members.is_none());
}

#[test]
fn filtered_navigation_tracks_selected_muted_channel_permissions_and_dm_order() {
    let mut state = guild_fixture(24, 3, 2);
    let mut cache = RowCache::default();
    cache.begin_frame((false, false, false));
    let before = cache.navigation(&state);
    let collapsed = HashSet::from(["category-2".into()]);
    let initial = nav_keys(&before, &state);
    assert!(initial.contains(&"channel-0"));
    assert!(!initial.contains(&"channel-1"));
    assert!(before.rows(&state).any(|(i, row)| matches!(row, NavigationRow::Item(item) if item.id == "channel-2")
        && before.hidden_by_category(&state, &collapsed, i)));
    assert!(before.rows(&state).any(|(i, row)| matches!(row, NavigationRow::Item(item) if item.id == "category-2")
        && !before.hidden_by_category(&state, &collapsed, i)));

    let mut next = state.clone();
    next.selected_channel_id = "channel-1".into();
    cache.snapshot_changed(&state, &next);
    let selected = cache.navigation(&next);
    assert_eq!(nav_keys(&selected, &next), legacy_nav_keys(&next));
    assert!(nav_keys(&selected, &next).contains(&"channel-1"));

    state = next.clone();
    next.guilds[0].guild_notifications.hide_muted_channels = false;
    cache.snapshot_changed(&state, &next);
    assert_eq!(nav_keys(&cache.navigation(&next), &next).len(), next.channels.len());

    state = next.clone();
    next.selected_guild_id.clear();
    next.direct_messages = vec![
        NavItem { id: "recent".into(), ..Default::default() },
        NavItem { id: "pinned".into(), is_pinned: true, ..Default::default() },
    ];
    cache.snapshot_changed(&state, &next);
    let private = cache.navigation(&next);
    assert_eq!(nav_keys(&private, &next), legacy_nav_keys(&next));
    state = next.clone();
    next.direct_messages[0].has_active_call = true;
    cache.snapshot_changed(&state, &next);
    assert_eq!(nav_keys(&cache.navigation(&next), &next), ["LLAMADAS", "recent", "FIJADOS", "pinned", "CONVERSACIONES"]);
}

#[test]
fn oversized_member_indexes_render_without_retention() {
    let state = guild_fixture(4, MAX_INDEX_BYTES / size_of::<usize>() + 1, 1);
    let mut cache = RowCache::default();
    cache.begin_frame((false, false, false));
    let index = cache.members(&state).unwrap();
    assert!(index.retained_bytes() > MAX_INDEX_BYTES);
    assert!(cache.members.is_none());
    assert_eq!(index.positions.len(), state.guild_members.len());
}

#[test]
#[ignore = "offline release-mode benchmark"]
fn shell_row_index_benchmark() {
    fn ns_per_frame(iterations: usize, mut visit: impl FnMut(usize) -> usize) -> u64 {
        let start = Instant::now();
        for frame in 0..iterations {
            black_box(visit(frame));
        }
        (start.elapsed().as_nanos() / iterations as u128) as u64
    }

    for (name, channels, members, roles, iterations) in [
        ("small", 24, 80, 10, 600),
        ("large", 1_000, 12_000, 100, 40),
    ] {
        let state = guild_fixture(channels, members, roles);
        let ctx = eframe::egui::Context::default();
        let collapsed = Arc::new(HashSet::from(["category-2".to_owned()]));
        ctx.data_mut(|data| data.insert_temp(super::super::category_key(&state), collapsed.clone()));
        let mut cache = RowCache::default();
        let density = (false, false, false);
        cache.begin_frame(density);
        let navigation = cache.navigation(&state);
        let member_index = cache.members(&state).unwrap();
        cache.end_frame();

        let legacy_navigation = || navigation_rows(black_box(&state)).into_iter().filter(|row| {
            !matches!(row, NavigationRow::Item(item) if super::super::hidden_by_category(&ctx, &state, item))
        }).count();
        let cached_navigation = |cache: &mut RowCache| cache.navigation(black_box(&state)).rows(&state)
            .filter(|(position, row)| !matches!(row, NavigationRow::Item(_))
                || !navigation.hidden_by_category(&state, &collapsed, *position))
            .count();
        cache.begin_frame(density);
        assert_eq!(legacy_navigation(), cached_navigation(&mut cache));
        cache.end_frame();

        let viewport = |frame: usize| {
            let top = (frame * 251) % (members * 64 - 900);
            top as f32 - 64. ..top as f32 + 856.
        };
        let old_frame = |frame: usize| {
            let window = viewport(frame);
            let mut y = 0.;
            let mut visited = 0;
            for row in member_rows(black_box(&state), &state.guild_members) {
                let height = if matches!(row, MemberListRow::Section { .. }) { 38. } else { 64. };
                if y + height >= window.start && y <= window.end { visited += 1; }
                y += height;
            }
            visited
        };
        let new_frame = |frame: usize, cache: &mut RowCache| {
            let window = viewport(frame);
            let index = cache.members(black_box(&state)).unwrap();
            let mut visited = 0;
            MemberIndex::visit(Some(&index), members, 64., 38., window, |span| {
                if !matches!(span, MemberSpan::Space(_)) { visited += 1; }
            });
            visited
        };
        cache.begin_frame(density);
        assert_eq!(old_frame(8), new_frame(8, &mut cache));
        cache.navigation(&state);
        cache.end_frame();

        let nav_rebuild = ns_per_frame(iterations, |_| legacy_navigation());
        let nav_reuse = ns_per_frame(iterations, |_| {
            cache.begin_frame(density);
            let result = cached_navigation(&mut cache);
            cache.end_frame();
            result
        });
        let members_rebuild = ns_per_frame(iterations, old_frame);
        let members_reuse = ns_per_frame(iterations, |frame| {
            cache.begin_frame(density);
            let result = new_frame(frame, &mut cache);
            cache.end_frame();
            result
        });
        let nav_cold = ns_per_frame(iterations, |_| NavigationIndex::new(black_box(&state)).retained_bytes());
        let members_cold = ns_per_frame(iterations, |_| MemberIndex::new(black_box(&state)).retained_bytes());
        println!("{}", serde_json::json!({
            "probe": "shell_rows",
            "fixture": name,
            "channels": state.channels.len(),
            "members": members,
            "iterations": iterations,
            "navigation_legacy_ns_per_frame": nav_rebuild,
            "navigation_cached_ns_per_frame": nav_reuse,
            "navigation_index_build_ns": nav_cold,
            "navigation_index_bytes": navigation.retained_bytes(),
            "members_legacy_ns_per_frame": members_rebuild,
            "members_cached_ns_per_frame": members_reuse,
            "members_index_build_ns": members_cold,
            "members_index_bytes": member_index.retained_bytes(),
        }));
    }
}
