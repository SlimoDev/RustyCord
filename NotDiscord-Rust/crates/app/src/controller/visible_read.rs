use super::*;
use notdiscord_core::api::ErrorKind;

pub(super) struct VisibleRead {
    account: String,
    generation: u64,
    nav: u64,
    guild: String,
    channel: String,
    anchor: Option<String>,
    restore_private: bool,
    fallback: bool,
    metadata: Option<Value>,
    member: Option<Value>,
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::controller::loopback_http::LoopbackHttp;
    use notdiscord_core::gateway::ConnectionChange;

    pub(in crate::controller) async fn next_reply(replies: &mut mpsc::UnboundedReceiver<Completed>) -> Completed {
        tokio::time::timeout(Duration::from_secs(5), replies.recv()).await.unwrap().unwrap()
    }

    pub(in crate::controller) async fn deliver(c: &mut Controller, reply: Completed) {
        if !c.accepts(&reply) { return; }
        let action = reply.action;
        let result = match reply.result {
            Ok(value) => c.complete(action.clone(), value).await,
            Err(error) => Err(error),
        };
        if let Err(error) = result {
            c.complete_failed(&action).await;
            c.completion_error(&action, error);
        }
    }

    pub(in crate::controller) fn session(c: &mut Controller, http: &LoopbackHttp) {
        c.api = Some(Api::offline_loopback(http.addr()).unwrap());
        c.state.signed_in = true;
        c.state.current_user = Some(Person { id: "1".into(), ..Default::default() });
        c.state.connection_phase = ConnectionPhase::Synchronized;
        c.state.direct_messages = [("42", "dm"), ("43", "group")].into_iter()
            .map(|(id, kind)| NavItem { id: id.into(), kind: kind.into(), ..Default::default() }).collect();
        c.state.guilds = ["50", "60"].into_iter()
            .map(|id| NavItem { id: id.into(), ..Default::default() }).collect();
        c.voice_guild = "50".into();
        c.voice_channel = "20".into();
        c.state.voice_connected = true;
    }

    fn guild(id: &str) -> Value {
        json!({"id":id,"roles":[{"id":id,"permissions":"66560"}]})
    }

    #[tokio::test]
    async fn plan_dic02_late_second_stage_deferral_preserves_anchor_and_uses_one_fallback() {
        let (mut c, _, mut replies) = Controller::test_fixture_with_replies();
        let mut http = LoopbackHttp::start().await;
        session(&mut c, &http);
        let anchor = json!({"anchorMessageId":"99","atBottom":false}).to_string();
        c.select_channel_at("42", &anchor).unwrap();
        let req = http.next().await;
        assert_eq!(req.path, "/api/v9/channels/42");
        req.reply(200, json!({"id":"42","type":1}));
        deliver(&mut c, next_reply(&mut replies).await).await;
        // The second future was captured while available, but has not been
        // polled. It must retire even when its reply arrives after reopening.
        c.connection_changed(ConnectionChange::new(ConnectionPhase::Cooldown, Duration::ZERO, false));
        let deferred = next_reply(&mut replies).await;
        assert_eq!(deferred.result.as_ref().unwrap()["deferred"], true);
        assert!(http.try_next().is_none());
        c.connection_changed(ConnectionChange::new(ConnectionPhase::Synchronized, Duration::ZERO, true));
        deliver(&mut c, deferred).await;
        let anchored = http.next().await;
        assert_eq!(anchored.path, "/api/v9/channels/42/messages?limit=50&around=99");
        anchored.reply(404, json!({}));
        deliver(&mut c, next_reply(&mut replies).await).await;
        let latest = http.next().await;
        assert_eq!(latest.path, "/api/v9/channels/42/messages?limit=50");
        latest.reply(200, json!([]));
        deliver(&mut c, next_reply(&mut replies).await).await;
        assert_eq!(c.state.chat_load, ChatLoad::Loaded);
        assert!(c.state.messages.is_empty() && !c.state.has_older_messages);
        assert!(http.try_next().is_none());
        assert_eq!(c.voice_channel, "20");
    }

    #[tokio::test]
    async fn plan_dic02_only_visible_allowed_target_loads_and_channels_keep_stable_server_voice() {
        let (mut c, _, mut replies) = Controller::test_fixture_with_replies();
        let mut http = LoopbackHttp::start().await;
        session(&mut c, &http);
        let (gateway, mut wire, worker) = GatewayHandle::offline_recorder(SafetyGate::default());
        c.gateway = Some(gateway.clone());
        c.state.selected_guild_id = "50".into();
        c.guild_raw = guild("50");
        c.self_member = json!({"roles":[]});
        c.guild_acl = Some(GuildAccess::from_values(&c.guild_raw, &c.self_member, "1"));
        let text = json!({"id":"21","guild_id":"50","type":0,"name":"Fixture text"});
        c.channels.insert("21".into(), text.clone());
        c.rebuild_channels();
        c.act(UiAction::id("channel", "21")).await.unwrap();
        let metadata = http.next().await;
        assert_eq!(metadata.path, "/api/v9/channels/21");
        metadata.reply(200, text);
        deliver(&mut c, next_reply(&mut replies).await).await;
        let page = http.next().await;
        assert_eq!(page.path, "/api/v9/channels/21/messages?limit=50");
        page.reply(200, json!([{"id":"101","channel_id":"21","content":"Same server fixture"}]));
        deliver(&mut c, next_reply(&mut replies).await).await;
        assert_eq!(c.state.messages[0].id, "101");

        c.connection_changed(ConnectionChange::new(ConnectionPhase::Cooldown, Duration::ZERO, false));
        c.act(UiAction::id("guild", "60")).await.unwrap();
        assert_eq!(c.state.selected_guild_id, "60");
        c.act(UiAction::id("channel", "42")).await.unwrap();
        c.act(UiAction::id("guild", "60")).await.unwrap();
        c.act(UiAction::id("channel", "43")).await.unwrap();
        c.act(UiAction::id("channel", "42")).await.unwrap();
        assert_eq!(c.state.chat_load, ChatLoad::Pending);
        assert!(http.try_next().is_none());
        c.connection_changed(ConnectionChange::new(ConnectionPhase::Synchronized, Duration::ZERO, true));
        let stale = http.next().await;
        assert_eq!(stale.path, "/api/v9/channels/42");
        stale.reply(200, json!({"id":"42","type":1}));
        let stale = next_reply(&mut replies).await;
        c.act(UiAction::id("guild", "60")).await.unwrap();
        assert!(!c.accepts(&stale));
        c.thread_catalog.replace("60", &[]);
        for (expected, data) in [
            ("/api/v9/guilds/60", guild("60")),
            ("/api/v9/guilds/60/members/1", json!({"roles":[]})),
            ("/api/v9/guilds/60/channels", json!([{"id":"61","guild_id":"60","type":0}])),
            ("/api/v9/channels/61", json!({"id":"61","guild_id":"60","type":0})),
            ("/api/v9/channels/61/messages?limit=50", json!([{"id":"111","channel_id":"61"}])),
        ] {
            let request = http.next().await;
            assert_eq!(request.path, expected);
            request.reply(200, data);
            deliver(&mut c, next_reply(&mut replies).await).await;
        }
        assert_eq!(c.state.messages[0].id, "111");
        assert_eq!(c.state.selected_channel_id, "61");
        assert_eq!(c.voice_channel, "20");
        assert!(c.state.voice_connected);
        while let Ok(frame) = wire.try_recv() { assert_ne!(frame["op"], 4); }
        gateway.stop();
        worker.await.unwrap();
    }

    #[tokio::test]
    async fn plan_dic02_permission_revocation_retires_cached_data_and_the_queued_history_result() {
        let (mut c, _, mut replies) = Controller::test_fixture_with_replies();
        let mut http = LoopbackHttp::start().await;
        session(&mut c, &http);
        c.state.selected_guild_id = "50".into();
        c.guild_raw = guild("50");
        c.self_member = json!({"roles":[]});
        c.guild_acl = Some(GuildAccess::from_values(&c.guild_raw, &c.self_member, "1"));
        let text = json!({"id":"21","guild_id":"50","type":0});
        c.channels.insert("21".into(), text.clone());
        c.rebuild_channels();
        c.cache.replace("21", vec![ChatMessage { id: "99".into(), channel_id: "21".into(), ..Default::default() }]);
        c.select_channel("21").unwrap();
        assert_eq!(c.state.messages[0].id, "99");
        http.next().await.reply(200, text);
        deliver(&mut c, next_reply(&mut replies).await).await;
        http.next().await.reply(200, json!([{"id":"100","channel_id":"21"}]));
        let stale = next_reply(&mut replies).await;
        c.dispatch("CHANNEL_UPDATE", json!({"id":"21","guild_id":"50","type":0,
            "permission_overwrites":[{"id":"50","type":0,"allow":"0","deny":"65536"}]})).await.unwrap();
        assert_eq!(c.state.chat_load, ChatLoad::Revoked);
        assert!(c.state.messages.is_empty() && c.cache.get("21").is_empty());
        assert!(!c.accepts(&stale));
        deliver(&mut c, stale).await;
        assert!(c.state.messages.is_empty());
        assert!(http.try_next().is_none());
    }

    #[tokio::test]
    async fn plan_dic02_rate_limit_requires_explicit_retry_and_forbidden_history_clears_cache() {
        let (mut c, _, mut replies) = Controller::test_fixture_with_replies();
        let mut http = LoopbackHttp::start().await;
        session(&mut c, &http);
        c.cache.replace("43", vec![ChatMessage { id: "99".into(), channel_id: "43".into(), ..Default::default() }]);
        c.select_channel("43").unwrap();
        http.next().await.reply(200, json!({"id":"43","type":3}));
        deliver(&mut c, next_reply(&mut replies).await).await;
        http.next().await.reply_after(429, json!({}), 1);
        deliver(&mut c, next_reply(&mut replies).await).await;
        assert_eq!(c.state.chat_load, ChatLoad::Failed);
        assert_eq!(c.state.messages[0].id, "99");
        c.connection_changed(ConnectionChange::new(ConnectionPhase::Cooldown, Duration::ZERO, false));
        c.connection_changed(ConnectionChange::new(ConnectionPhase::Synchronized, Duration::ZERO, false));
        assert!(tokio::time::timeout(Duration::from_millis(30), http.next()).await.is_err());
        c.act(UiAction::new("chat-retry")).await.unwrap();
        let next = http.next().await;
        assert_eq!(next.path, "/api/v9/channels/43/messages?limit=50");
        next.reply(403, json!({}));
        deliver(&mut c, next_reply(&mut replies).await).await;
        assert_eq!(c.state.chat_load, ChatLoad::Revoked);
        assert!(c.state.messages.is_empty() && c.cache.get("43").is_empty());
    }

    #[tokio::test]
    async fn plan_dic02_home_falls_back_to_friends_and_retires_denied_private_cache() {
        for status in [403, 404] {
            let (mut c, _, mut replies) = Controller::test_fixture_with_replies();
            let mut http = LoopbackHttp::start().await;
            session(&mut c, &http);
            c.state.selected_guild_id = "50".into();
            c.last_private_channel = "42".into();
            c.cache.replace("42", vec![ChatMessage {
                id: "99".into(), channel_id: "42".into(), ..Default::default()
            }]);
            c.connection_changed(ConnectionChange::new(ConnectionPhase::Cooldown, Duration::ZERO, false));
            c.act(UiAction::id("guild", "")).await.unwrap();
            assert_eq!(c.state.messages[0].id, "99");
            c.connection_changed(ConnectionChange::new(ConnectionPhase::Synchronized, Duration::ZERO, true));
            let request = http.next().await;
            assert_eq!(request.path, "/api/v9/channels/42");
            request.reply(status, json!({}));
            deliver(&mut c, next_reply(&mut replies).await).await;
            assert_eq!(c.state.view, "friends");
            assert!(c.last_private_channel.is_empty());
            assert!(c.state.messages.is_empty() && c.cache.get("42").is_empty());
            assert_eq!(c.voice_channel, "20");
            assert!(http.try_next().is_none());
        }
    }
}

impl VisibleRead {
    fn current(&self, c: &Controller) -> bool {
        c.state.view == "chat"
            && self.account == c.me()
            && self.generation == c.generation
            && self.nav == c.nav
            && self.guild == c.state.selected_guild_id
            && self.channel == c.state.selected_channel_id
    }

    fn route(&self) -> String {
        if !self.channel.is_empty() {
            if self.metadata.is_none() {
                return format!("channels/{}", self.channel);
            }
            let anchor = if self.fallback { None } else { self.anchor.as_deref() };
            return message_page_route(&self.channel, anchor);
        }
        if self.metadata.is_none() {
            format!("guilds/{}", self.guild)
        } else if self.member.is_none() {
            format!("guilds/{}/members/{}", self.guild, self.account)
        } else {
            format!("guilds/{}/channels", self.guild)
        }
    }
}

impl Controller {
    pub(super) fn queue_visible_read(&mut self, anchor_extra: &str) {
        self.visible_read = Some(VisibleRead {
            account: self.me(),
            generation: self.generation,
            nav: self.nav,
            guild: self.state.selected_guild_id.clone(),
            channel: self.state.selected_channel_id.clone(),
            anchor: restore_anchor(anchor_extra),
            restore_private: anchor_extra == "restore-private",
            fallback: false,
            metadata: None,
            member: None,
        });
        self.state.chat_load = ChatLoad::Pending;
        self.publish();
    }

    pub(super) fn same_visible_read(&self, guild: &str, channel: &str, anchor_extra: &str) -> bool {
        matches!(self.state.chat_load, ChatLoad::Pending | ChatLoad::Loading)
            && self.visible_read.as_ref().is_some_and(|demand| {
                demand.current(self) && demand.guild == guild && demand.channel == channel
                    && demand.restore_private == (anchor_extra == "restore-private")
                    && demand.anchor == restore_anchor(anchor_extra)
            })
    }

    pub(super) fn visible_read_allowed(&self) -> bool {
        let channel = &self.state.selected_channel_id;
        if channel.is_empty() {
            return self.state.guilds.iter().any(|guild| guild.id == self.state.selected_guild_id);
        }
        if !self.state.channel_access.can_view || !self.state.channel_access.can_read_history {
            return false;
        }
        if self.state.selected_guild_id.is_empty() {
            return self.state.direct_messages.iter().any(|entry| {
                entry.id == *channel
                    && entry.access.as_ref().is_none_or(|access| {
                        !access.known || access.can_view && access.can_read_history
                    })
            });
        }
        self.channels.get(channel).is_some_and(|value| {
            let access = self.channel_access(value);
            access.can_view && access.can_read_history
        })
    }

    pub(super) fn revoke_visible_read(&mut self) {
        self.cancel_view_requests();
        self.state.messages.clear();
        self.state.chat_load = ChatLoad::Revoked;
        self.state.has_older_messages = false;
        self.publish();
    }

    pub(super) fn refresh_after_reidentify(&mut self) {
        if self.state.view != "chat"
            || self.state.selected_channel_id.is_empty()
            || !matches!(self.state.chat_load, ChatLoad::Idle | ChatLoad::Loaded)
            || !self.visible_read_allowed()
        {
            return;
        }
        if let Some(demand) = self.visible_read.as_mut() {
            demand.fallback = false;
            demand.metadata = None;
            self.state.chat_load = ChatLoad::Pending;
        } else {
            self.queue_visible_read("");
        }
    }

    pub(super) fn admit_visible_read(&mut self) {
        if self.transport_suspended() || self.state.chat_load != ChatLoad::Pending {
            return;
        }
        let Some(demand) = self.visible_read.as_ref().filter(|demand| demand.current(self)) else {
            return;
        };
        if !self.visible_read_allowed() {
            self.revoke_visible_read();
            return;
        }
        let Some(api) = self.api.as_ref() else {
            return;
        };
        if api.safety().state() != SafetyState::Allowed { return; }
        let api = api.clone();
        let path = demand.route();
        self.loading_channel = demand.channel.clone();
        self.state.chat_load = ChatLoad::Loading;
        self.launch(UiAction::new("__view-read"), Some(self.nav), async move {
            // One request per step. A 429 updates the API's retained deadlines
            // and is reported to the view for an explicit retry.
            Ok(match api.get_once(&path).await {
                Ok(data) => json!({"data":data}),
                Err(error) if error.kind == ErrorKind::TransportUnavailable => json!({"deferred":true}),
                Err(error) => json!({"status":error.status,"error":error.message}),
            })
        });
        self.publish();
    }

    pub(super) fn fail_visible_read(&mut self) {
        if self.state.chat_load != ChatLoad::Revoked {
            self.state.chat_load = ChatLoad::Failed;
        }
        self.guild_load.clear();
        self.loading_channel.clear();
        self.pending_deltas.clear();
        self.pending_delta_bytes = 0;
        self.publish();
    }

    pub(super) fn retry_visible_read(&mut self) -> Result<(), String> {
        if self.state.chat_load != ChatLoad::Failed || self.state.view != "chat" {
            return Ok(());
        }
        if self.state.selected_channel_id.is_empty() {
            return self.select_guild(&self.state.selected_guild_id.clone());
        }
        if self.visible_read.as_ref().is_some_and(|demand| demand.current(self)) {
            self.state.chat_load = ChatLoad::Pending;
            self.admit_visible_read();
            self.publish();
            Ok(())
        } else {
            self.select_channel(&self.state.selected_channel_id.clone())
        }
    }

    /// Advance on the actor so every new API clone uses current admission
    /// and ACL. A completed stage can survive a close and a later reopening.
    pub(super) fn complete_visible_read(
        &mut self,
        value: Value,
    ) -> Result<Option<(UiAction, Value)>, String> {
        let Some(mut demand) = self.visible_read.take() else { return Ok(None); };
        if !demand.current(self) || self.state.chat_load != ChatLoad::Loading {
            return Ok(None);
        }
        if !self.visible_read_allowed() {
            self.revoke_visible_read();
            return Ok(None);
        }
        let status = value["status"].as_u64();
        let reading_history = !demand.channel.is_empty() && demand.metadata.is_some();
        let around_anchor = reading_history && !demand.fallback && demand.anchor.is_some();
        let next = if b(&value, "deferred") {
            None
        } else if around_anchor && (status == Some(404)
            || value["data"].as_array().is_some_and(|messages| {
                !messages.iter().any(|message| message["id"].as_str() == demand.anchor.as_deref())
            }))
        {
            demand.fallback = true;
            None
        } else if let Some(error) = value["error"].as_str() {
            if demand.restore_private && matches!(status, Some(403 | 404)) {
                self.cache.replace(&demand.channel, Vec::new());
                let mut action = UiAction::id("__messages", &demand.channel);
                action.extra = "restore-private".into();
                return Ok(Some((action, json!({"privateUnavailable":true}))));
            }
            if matches!(status, Some(403 | 404)) && !demand.channel.is_empty() {
                self.state.channel_access.can_read_history = false;
                self.cache.replace(&demand.channel, Vec::new());
                self.state.pinned_messages.clear();
                self.revoke_visible_read();
            } else {
                self.visible_read = Some(demand);
            }
            return Err(error.into());
        } else {
            let data = value.get("data").cloned().unwrap_or_default();
            if demand.channel.is_empty() {
                if demand.metadata.is_none() {
                    demand.metadata = Some(data);
                    None
                } else if demand.member.is_none() {
                    demand.member = Some(data);
                    None
                } else {
                    Some((UiAction::id("__guild", &demand.guild), json!({
                        "guild":demand.metadata.take(),"member":demand.member.take(),"channels":data,
                    })))
                }
            } else if !reading_history {
                if s(&data, "id") != demand.channel {
                    return Err("Discord devolvió una conversación distinta.".into());
                }
                if !self.valid_visible_channel_metadata(&demand.guild, &demand.channel, &data) {
                    self.state.channel_access.can_read_history = false;
                    self.cache.replace(&demand.channel, Vec::new());
                    self.revoke_visible_read();
                    return Ok(None);
                }
                demand.metadata = Some(data);
                None
            } else if data.is_array() {
                Some((UiAction::id("__messages", &demand.channel), json!({
                    "channel":demand.metadata.take(),"messages":data,
                })))
            } else {
                return Err("Discord devolvió un historial no válido.".into());
            }
        };
        self.visible_read = Some(demand);
        if next.is_none() {
            self.state.chat_load = ChatLoad::Pending;
            self.admit_visible_read();
            self.publish();
        }
        Ok(next)
    }

    fn valid_visible_channel_metadata(&self, guild: &str, channel: &str, data: &Value) -> bool {
        if guild.is_empty() {
            return matches!(i(data, "type"), 1 | 3);
        }
        if data.get("guild_id").is_some_and(|id| id.as_str() != Some(guild)) {
            return false;
        }
        let Some(mut value) = self.channels.get(channel).cloned() else { return false; };
        if let (Some(current), Some(new)) = (value.as_object_mut(), data.as_object()) {
            current.extend(new.clone());
        }
        let allowed = self.channel_access(&value);
        allowed.can_view && allowed.can_read_history
    }
}
