//! Visibility for friends outside the selected guild. Reuse the normal
//! participant cache. Never fetch a friend's location, open or join a call.
use super::*;

#[derive(Default)]
pub(super) struct VisibleChannels(HashMap<String, HashSet<String>>);

impl VisibleChannels {
    fn replace(&mut self, guild: &str, channels: Vec<String>) {
        self.0.remove(guild);
        if channels.is_empty() || !parsing::valid_id(guild) || self.0.len() >= 500 {
            return;
        }
        let free = 4096usize.saturating_sub(self.0.values().map(HashSet::len).sum());
        if free > 0 {
            self.0.insert(guild.into(), channels.into_iter().take(free.min(256)).collect());
        }
    }

    pub(super) fn project(&self, state: &mut AppSnapshot) {
        state.friends_in_voice.clear();
        if !state.signed_in || state.connection_phase != ConnectionPhase::Synchronized
            || state.network_safety != SafetyState::Allowed || self.0.is_empty()
            || state.guild_voice_members.is_empty() || state.relationships.is_empty()
        {
            return;
        }
        let guilds: HashSet<_> = state.guilds.iter().map(|g| g.id.as_str()).collect();
        let speaking: HashSet<_> = state.guild_voice_members.iter()
            .filter(|voice| guilds.contains(voice.guild_id.as_str())
                && self.0.get(&voice.guild_id).is_some_and(|set| set.contains(&voice.channel_id)))
            .map(|voice| voice.user.id.as_str()).collect();
        for friend in &state.relationships {
            if friend.kind == 1 && speaking.contains(friend.user.id.as_str())
                && !state.current_user.as_ref().is_some_and(|me| me.id == friend.user.id)
            {
                state.friends_in_voice.insert(friend.user.id.clone());
            }
        }
    }
}

impl Controller {
    pub(super) fn loaded_voice_channels(&mut self, value: &Value) {
        let me = self.me();
        let mut member = value["member"].clone();
        // The authenticated @me response may omit a nested user.
        if member.is_object() && member.get("user").is_none() { member["user_id"] = json!(me); }
        let visible = GuildAccess::visible_voice_channels(
            &value["guild"], items(&value["channels"]), &[member], &me,
        );
        self.friend_voice.replace(&self.state.selected_guild_id, visible);
    }

    pub(super) fn observe_friend_voice_access(&mut self, kind: &str, data: &Value, me: &str) {
        match kind {
            "READY_CATALOG" => {
                // A new Identify does not replay leaves from the previous session.
                self.friend_voice.0.clear();
                self.state.guild_voice_members.clear();
            }
            "READY_METADATA" => {
                if let Some(guilds) = data["visible_voice_channels"].as_object() {
                    for (guild, channels) in guilds.iter().take(500) {
                        self.friend_voice.replace(guild, items(channels).iter().take(256)
                            .filter_map(Value::as_str).filter(|id| parsing::valid_id(id))
                            .map(str::to_owned).collect());
                    }
                }
                for seed in items(&data["guild_voice_states"]).iter().take(500) {
                    if seed["partial"] == true {
                        // A truncated snapshot does not confirm omitted members.
                        self.reset_guild_voice_snapshot(&s(seed, "guild_id"));
                    }
                }
            }
            "GUILD_CREATE" | "GUILD_UPDATE" | "GUILD_DELETE" => {
                let guild = s(data, "id");
                if kind == "GUILD_DELETE" || b(data, "unavailable") {
                    self.friend_voice.0.remove(&guild);
                    self.reset_guild_voice_snapshot(&guild);
                } else if let Some(channels) = data["channels"].as_array() {
                    self.friend_voice.replace(&guild,
                        GuildAccess::visible_voice_channels(data, channels, &[], me));
                } else if kind == "GUILD_CREATE" || data.get("roles").is_some()
                    || data.get("owner_id").is_some() {
                    self.friend_voice.0.remove(&guild);
                }
            }
            "CHANNEL_UPDATE" | "CHANNEL_DELETE" => {
                let id = s(data, "id");
                if kind == "CHANNEL_DELETE" || data.get("permission_overwrites").is_some()
                    || data.get("parent_id").is_some()
                    || data.get("type").is_some_and(|v| !matches!(v.as_i64(), Some(2 | 13)))
                {
                    for channels in self.friend_voice.0.values_mut() { channels.remove(&id); }
                    if kind == "CHANNEL_DELETE" {
                        self.state.guild_voice_members.retain(|member| member.channel_id != id);
                    }
                } else { return; }
            }
            "GUILD_MEMBER_REMOVE" | "GUILD_MEMBER_UPDATE"
                if s(&data["user"], "id") == me || s(data, "user_id") == me => {
                if kind == "GUILD_MEMBER_UPDATE" && data.get("roles").is_none() { return; }
                let guild = s(data, "guild_id");
                self.friend_voice.0.remove(&guild);
                if kind == "GUILD_MEMBER_REMOVE" { self.reset_guild_voice_snapshot(&guild); }
            }
            "GUILD_ROLE_CREATE" | "GUILD_ROLE_UPDATE" | "GUILD_ROLE_DELETE" => {
                self.friend_voice.0.remove(&s(data, "guild_id"));
            }
            _ => return,
        }
        self.publish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(c: &Controller) -> bool {
        let mut frame = c.state.clone();
        c.friend_voice.project(&mut frame);
        frame.friends_in_voice.contains("2")
    }

    #[tokio::test]
    async fn mutual_voice_without_opening_a_guild_is_scoped_to_visible_channels_and_friends() {
        let (mut c, _) = Controller::test_fixture();
        c.state.current_user = Some(Person { id: "1".into(), ..Default::default() });
        c.state.signed_in = true;
        c.state.connection_phase = ConnectionPhase::Synchronized;
        c.state.guilds.push(NavItem {id:"10".into(), ..Default::default()});
        c.state.relationships.push(Relationship {
            user: Person {id:"2".into(), ..Default::default()}, kind:1, ..Default::default()
        });
        let guild = json!({"id":"10","name":"Fixture","roles":[{"id":"10","permissions":"1024"}],
            "channels":[{"type":2,"id":"11","permission_overwrites":[]},
                        {"type":2,"id":"12","permission_overwrites":[{"id":"20","type":0,"deny":"1024","allow":"0"}]}]});
        let ready = notdiscord_core::gateway::ready_metadata(&json!({
            "user":{"id":"1"},"guilds":[guild],"merged_members":[[{"user_id":"1","roles":["20"]}]]
        }));
        assert_eq!(ready["visible_voice_channels"]["10"],json!(["11"]));
        c.dispatch("READY_METADATA",ready).await.unwrap();
        let event = |id: &str| json!({"guild_id":"10","user_id":"2","channel_id":id});
        c.dispatch("VOICE_STATE_UPDATE",event("11")).await.unwrap();
        assert!(listed(&c));
        c.state.connection_phase = ConnectionPhase::Recovering;
        assert!(!listed(&c));
        c.state.connection_phase = ConnectionPhase::Synchronized;
        c.state.relationships[0].kind = 3;
        assert!(!listed(&c));
        c.state.relationships[0].kind = 1;
        c.dispatch("VOICE_STATE_UPDATE",event("12")).await.unwrap();
        assert!(!listed(&c));
        c.dispatch("VOICE_STATE_UPDATE",event("11")).await.unwrap();
        assert!(listed(&c));
        c.dispatch("VOICE_STATE_UPDATE",json!({"guild_id":"10","user_id":"2","channel_id":null})).await.unwrap();
        assert!(!listed(&c));
        c.dispatch("VOICE_STATE_UPDATE",json!({"user_id":"2","channel_id":"11"})).await.unwrap();
        assert!(!listed(&c));
        c.dispatch("VOICE_STATE_UPDATE",event("11")).await.unwrap();
        c.dispatch("CHANNEL_UPDATE",json!({"guild_id":"10","id":"11","permission_overwrites":[{"id":"1","type":1,"deny":"1024"}]})).await.unwrap();
        assert!(!listed(&c));
        let mut created = guild;
        created["voice_states"] = json!([{"user_id":"2","channel_id":"11"}]);
        c.dispatch("GUILD_CREATE", created).await.unwrap();
        assert!(listed(&c));
        c.dispatch("GUILD_DELETE",json!({"id":"10","unavailable":true})).await.unwrap();
        assert!(!listed(&c));
        assert!(c.state.selected_guild_id.is_empty() && c.api.is_none() && c.gateway.is_none());
    }
}
