//! Bounded observations of private calls, separate from invitations and media.
use super::*;

const RECORD_LIMIT: usize = 64;
const UNANSWERED_LIMIT: usize = 4;
const REQUEST_HISTORY_LIMIT: usize = 4096;
const RESPONSE_WINDOW: Duration = Duration::from_secs(10);
fn newer_id(candidate: &str, previous: &str) -> bool {
    candidate.parse::<u64>().ok().zip(previous.parse::<u64>().ok()).is_some_and(|(candidate, previous)|candidate > previous)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn visible_group(c: &mut Controller) {
        c.state.signed_in = true;
        c.state.current_user = Some(Person {id:"1".into(),..Default::default()});
        c.state.view = "chat".into();c.state.selected_channel_id = "20".into();
        c.state.selected_channel_kind = "group".into();
        c.state.channel_access = ChannelAccess::private();
        c.state.direct_messages.push(NavItem {id:"20".into(),kind:"group".into(),..Default::default()});
    }
    #[tokio::test]
    async fn visible_demand_waits_for_sync_queries_once_and_never_acquires_media_or_rings() {
        let (mut c,_,mut replies) = Controller::test_fixture_with_replies();visible_group(&mut c);
        let (gateway,mut wire,task) = GatewayHandle::offline_recorder(SafetyGate::default());
        c.gateway = Some(gateway.clone());c.state.connection_phase = ConnectionPhase::Connecting;
        c.advance_call_discovery();
        assert!(c.observed_calls.flight.is_none() && wire.try_recv().is_err());
        c.state.connection_phase = ConnectionPhase::Synchronized;
        for _ in 0..20 {c.advance_call_discovery();}
        assert_eq!(wire.recv().await.unwrap(),json!({"op":13,"d":{"channel_id":"20"}}));
        let done = replies.recv().await.unwrap();c.complete(done.action,done.result.unwrap()).await.unwrap();
        c.dispatch("CALL_CREATE",json!({"channel_id":"20","message_id":"100","ringing":[],
            "voice_states":[{"user_id":"2","channel_id":"20"},{"user_id":"3","channel_id":"20"}]})).await.unwrap();
        assert_eq!(c.state.incoming_calls[0].participants.len(),2);
        assert!(c.state.incoming_calls[0].is_active() && c.state.direct_messages[0].has_active_call);
        for _ in 0..20 {c.advance_call_discovery();}
        assert!(wire.try_recv().is_err() && c.media.is_none() && c.voice_channel.is_empty());
        assert!(!c.state.voice_connected && !c.state.voice_connecting && !c.state.incoming_calls[0].ringing);
        gateway.stop();task.await.unwrap();
    }
    #[tokio::test]
    async fn deleted_call_tombstone_rejects_old_query_response_and_new_instance_clears_media_flags() {
        let (mut c,_) = Controller::test_fixture();visible_group(&mut c);
        let call = json!({"channel_id":"20","message_id":"100","ringing":[],
            "voice_states":[{"user_id":"2","channel_id":"20","self_video":true,"self_stream":true}]});
        c.dispatch("CALL_CREATE",call.clone()).await.unwrap();
        c.dispatch("CALL_DELETE",json!({"channel_id":"20"})).await.unwrap();
        for kind in ["CALL_CREATE","CALL_UPDATE"] {c.dispatch(kind,call.clone()).await.unwrap();}
        assert!(c.state.incoming_calls.is_empty() && !c.state.direct_messages[0].has_active_call);
        c.dispatch("CALL_CREATE",json!({"channel_id":"20","message_id":"101","ringing":[],
            "voice_states":[{"user_id":"2","channel_id":"20"}]})).await.unwrap();
        let peer = &c.state.incoming_calls[0].call_participants[0];
        assert!(!peer.self_video && !peer.screen_sharing && !peer.camera_announcement_known);
    }
    #[tokio::test]
    async fn query_snapshot_cannot_overwrite_a_newer_call_roster_or_voice_departure() {
        for delta in ["CALL_UPDATE","VOICE_STATE_UPDATE"] {
            let (mut c,_,mut replies)=Controller::test_fixture_with_replies();visible_group(&mut c);
            c.state.connection_phase=ConnectionPhase::Synchronized;
            let old=json!({"channel_id":"20","message_id":"100","ringing":[],"voice_states":[{"user_id":"2","channel_id":"20"}]});

            let (gateway,mut wire,task)=GatewayHandle::offline_recorder(SafetyGate::default());c.gateway=Some(gateway.clone());
            c.advance_call_discovery();assert_eq!(wire.recv().await.unwrap()["op"],13);
            let done=replies.recv().await.unwrap();c.complete(done.action,done.result.unwrap()).await.unwrap();
            c.dispatch("CALL_UPDATE",json!({"channel_id":"20","message_id":"100","ringing":[],"voice_states":[{"user_id":"2","channel_id":"20"}]})).await.unwrap();
            let value=if delta=="CALL_UPDATE" {json!({"channel_id":"20","message_id":"100","ringing":[],"voice_states":[]})}
                else {json!({"user_id":"2","channel_id":null})};
            c.dispatch(delta,value).await.unwrap();
            assert!(c.observed_calls.flight.is_some(),"a delta does not acknowledge the query response");
            c.dispatch("CALL_CREATE",old).await.unwrap();
            assert!(c.state.incoming_calls[0].participants.is_empty());
            assert!(!c.state.direct_messages[0].has_active_call&&c.observed_calls.flight.is_none());
            gateway.stop();task.await.unwrap();
        }
    }
    #[tokio::test]
    async fn complete_empty_roster_ends_activity_but_omitted_and_truncated_rosters_are_unknown() {
        let (mut c,_) = Controller::test_fixture();visible_group(&mut c);
        c.dispatch("CALL_CREATE",json!({"channel_id":"20","ringing":[],"voice_states":[{"user_id":"2"}]})).await.unwrap();
        c.dispatch("CALL_UPDATE",json!({"channel_id":"20","voice_states":null})).await.unwrap();
        assert_eq!(c.state.incoming_calls[0].participants.len(),1);
        let states:Vec<_> = (3..30).map(|id|json!({"user_id":id.to_string()})).collect();
        c.dispatch("CALL_UPDATE",json!({"channel_id":"20","voice_states":states})).await.unwrap();
        assert!(!c.state.incoming_calls[0].roster_complete && c.state.incoming_calls[0].participants.len()<=25);
        c.dispatch("CALL_UPDATE",json!({"channel_id":"20","ringing":[],"voice_states":[]})).await.unwrap();
        assert!(!c.state.incoming_calls[0].is_active() && !c.state.direct_messages[0].has_active_call);
    }
    async fn emitted_query(c: &mut Controller, replies: &mut mpsc::UnboundedReceiver<Completed>, wire: &mut mpsc::Receiver<Value>) -> UiAction {
        let channel = c.state.selected_channel_id.clone();
        c.advance_call_discovery();
        assert_eq!(wire.recv().await.unwrap(), json!({"op":13,"d":{"channel_id":channel}}));
        let done = replies.recv().await.unwrap();
        c.complete(done.action.clone(), done.result.unwrap()).await.unwrap();
        done.action
    }
    fn expire_query(c: &mut Controller) {
        c.observed_calls.flight.as_mut().unwrap().deadline = Some(Instant::now() - Duration::from_millis(1));
        c.advance_call_discovery();
        assert!(c.observed_calls.flight.is_none());
    }
    #[tokio::test]
    async fn resume_preserves_the_budget_but_fresh_ready_rechecks_the_visible_channel() {
        use notdiscord_core::gateway::ConnectionChange;
        let (mut c, _, mut replies) = Controller::test_fixture_with_replies();
        visible_group(&mut c);
        let (gateway, mut wire, task) = GatewayHandle::offline_recorder(SafetyGate::default());
        c.gateway = Some(gateway.clone());
        c.state.connection_phase = ConnectionPhase::Synchronized;
        let old = emitted_query(&mut c, &mut replies, &mut wire).await;
        expire_query(&mut c);
        assert!(c.visible_call_discovery_uncertain());

        c.connection_changed(ConnectionChange::new(ConnectionPhase::Recovering, Duration::ZERO, false));
        c.connection_changed(ConnectionChange::new(ConnectionPhase::Synchronized, Duration::ZERO, true));
        c.advance_call_discovery();
        assert!(c.visible_call_discovery_uncertain() && wire.try_recv().is_err());

        c.connection_changed(ConnectionChange::new(ConnectionPhase::Recovering, Duration::ZERO, false));
        c.dispatch("READY_CATALOG", json!({})).await.unwrap();
        c.advance_call_discovery();
        assert!(wire.try_recv().is_err());
        c.connection_changed(ConnectionChange::new(ConnectionPhase::Synchronized, Duration::ZERO, false));
        let current = emitted_query(&mut c, &mut replies, &mut wire).await;
        c.complete(old, json!({"notSent":true})).await.unwrap();
        assert_eq!(c.observed_calls.flight.as_ref().unwrap().token.to_string(), current.extra);
        c.dispatch("CALL_CREATE", json!({"channel_id":"20","message_id":"100","voice_states":[{"user_id":"2"}],"ringing":[]})).await.unwrap();
        assert!(c.state.incoming_calls[0].is_joinable() && !c.visible_call_discovery_uncertain());
        assert!(c.observed_calls.flight.is_none() && c.media.is_none());
        gateway.stop(); task.await.unwrap();
    }
    #[tokio::test]
    async fn existing_fresh_event_satisfies_visible_demand_and_resumed_preserves_its_authority() {
        use notdiscord_core::gateway::ConnectionChange;
        let (mut c, _, replies) = Controller::test_fixture_with_replies();
        visible_group(&mut c);
        let (gateway, mut wire, task) = GatewayHandle::offline_recorder(SafetyGate::default());
        c.gateway = Some(gateway.clone());
        c.state.connection_phase = ConnectionPhase::Synchronized;
        c.dispatch("CALL_CREATE", json!({"channel_id":"20","message_id":"100","voice_states":[{"user_id":"2"}],"ringing":[]})).await.unwrap();
        let instance = c.state.incoming_calls[0].instance_id;
        c.connection_changed(ConnectionChange::new(ConnectionPhase::Recovering, Duration::ZERO, false));
        c.connection_changed(ConnectionChange::new(ConnectionPhase::Synchronized, Duration::ZERO, true));
        c.advance_call_discovery();
        assert!(c.state.incoming_calls[0].is_joinable() && replies.is_empty() && wire.try_recv().is_err());
        assert_eq!(c.state.incoming_calls[0].instance_id, instance);

        c.fresh_call_discovery_transport();
        assert!(!c.state.incoming_calls[0].is_joinable() && c.visible_call_discovery_uncertain());
        c.dispatch("CALL_CREATE", json!({"channel_id":"20","message_id":"100","voice_states":[{"user_id":"2"}],"ringing":[]})).await.unwrap();
        c.advance_call_discovery();
        assert!(c.state.incoming_calls[0].is_joinable() && replies.is_empty() && wire.try_recv().is_err());
        assert_ne!(c.state.incoming_calls[0].instance_id, instance);
        gateway.stop(); task.await.unwrap();
    }
    #[tokio::test]
    async fn unknown_write_retains_newer_event_guard_and_definite_failure_spends_its_admission() {
        for not_sent in [false, true] {
            let (mut c, _, mut replies) = Controller::test_fixture_with_replies();
            visible_group(&mut c);
            c.state.connection_phase = ConnectionPhase::Synchronized;
            let (gateway, mut wire, task) = GatewayHandle::offline_recorder(SafetyGate::default());
            c.gateway = Some(gateway.clone());
            c.advance_call_discovery();
            wire.recv().await.unwrap();
            let done = replies.recv().await.unwrap();
            c.complete(done.action, json!({"notSent":not_sent})).await.unwrap();
            assert_eq!(c.observed_calls.records["20"].queries.len(), usize::from(!not_sent));
            assert!(c.visible_call_discovery_uncertain());
            if !not_sent { expire_query(&mut c); }
            for _ in 0..20 { c.advance_call_discovery(); }
            assert!(wire.try_recv().is_err());
            gateway.stop(); task.await.unwrap();
        }
    }
    #[tokio::test]
    async fn latest_visible_chat_wins_while_a_silent_query_is_in_flight() {
        let (mut c, _, mut replies) = Controller::test_fixture_with_replies();
        visible_group(&mut c);
        c.state.connection_phase = ConnectionPhase::Synchronized;
        let (gateway, mut wire, task) = GatewayHandle::offline_recorder(SafetyGate::default());
        c.gateway = Some(gateway.clone());
        emitted_query(&mut c, &mut replies, &mut wire).await;
        for channel in ["21", "22", "20", "22"] {
            c.state.direct_messages.push(NavItem { id: channel.into(), kind:"group".into(), ..Default::default() });
            c.state.selected_channel_id = channel.into();
            c.advance_call_discovery();
        }
        assert!(wire.try_recv().is_err());
        c.state.selected_channel_id = "20".into();
        expire_query(&mut c);
        c.state.selected_channel_id = "22".into();
        emitted_query(&mut c, &mut replies, &mut wire).await;
        assert!(!c.observed_calls.history.contains_key("21"));
        c.dispatch("CALL_CREATE", json!({"channel_id":"22","message_id":"110","ringing":[]})).await.unwrap();
        assert!(c.visible_call_discovery_uncertain() && !c.state.incoming_calls[0].is_joinable());
        c.advance_call_discovery();
        assert!(wire.try_recv().is_err());
        c.dispatch("CALL_DELETE", json!({"channel_id":"22"})).await.unwrap();
        assert!(c.observed_calls.flight.is_none() && !c.visible_call_discovery_uncertain());
        gateway.stop(); task.await.unwrap();
    }
    #[tokio::test]
    async fn no_call_records_recycle_without_rearming_admissions() {
        let (mut c, _, mut replies) = Controller::test_fixture_with_replies();
        visible_group(&mut c);
        c.state.connection_phase = ConnectionPhase::Synchronized;
        let (gateway, mut wire, task) = GatewayHandle::offline_recorder(SafetyGate::default());
        c.gateway = Some(gateway.clone());
        for number in 20..90 {
            let channel = number.to_string();
            c.state.direct_messages.push(NavItem { id: channel.clone(), kind:"group".into(), ..Default::default() });
            c.state.selected_channel_id = channel.clone();
            emitted_query(&mut c, &mut replies, &mut wire).await;
            c.dispatch("CALL_DELETE", json!({"channel_id":channel})).await.unwrap();
        }
        assert_eq!(c.observed_calls.records.len(), RECORD_LIMIT);
        let evicted = (20..90).map(|number| number.to_string()).find(|channel| !c.observed_calls.records.contains_key(channel)).unwrap();
        c.state.selected_channel_id = evicted;
        c.advance_call_discovery();
        assert!(wire.try_recv().is_err() && !c.visible_call_discovery_uncertain());
        c.dispatch("CALL_CREATE", json!({"channel_id":"999","message_id":"1000","voice_states":[{"user_id":"2"}],"ringing":[]})).await.unwrap();
        assert!(c.state.incoming_calls.iter().any(|call| call.channel_id == "999"));
        assert_eq!(c.observed_calls.records.len(), RECORD_LIMIT);
        gateway.stop(); task.await.unwrap();
    }
    #[tokio::test]
    async fn bounded_authority_never_evicts_call_tombstones_in_the_same_session() {
        let (mut c, _) = Controller::test_fixture();
        visible_group(&mut c);
        for number in 100..100 + RECORD_LIMIT {
            let channel = number.to_string();
            let message = (number + 1000).to_string();
            c.dispatch("CALL_CREATE", json!({"channel_id":channel,"message_id":message,"voice_states":[],"ringing":[]})).await.unwrap();
            c.dispatch("CALL_DELETE", json!({"channel_id":channel})).await.unwrap();
        }
        c.state.direct_messages.push(NavItem { id:"999".into(), kind:"group".into(), ..Default::default() });
        c.state.selected_channel_id = "999".into();
        assert!(c.visible_call_discovery_uncertain());
        assert_eq!(c.observed_calls.records.len(), RECORD_LIMIT);
        c.dispatch("CALL_CREATE", json!({"channel_id":"100","message_id":"1100","voice_states":[{"user_id":"2"}]})).await.unwrap();
        assert!(c.state.incoming_calls.is_empty());
        c.fresh_call_discovery_transport();
        assert!(c.observed_calls.records.is_empty() && !c.visible_call_discovery_uncertain());
    }
    #[tokio::test]
    async fn request_history_and_unanswered_limits_stop_new_work_until_a_fresh_session() {
        let (mut c, _, mut replies) = Controller::test_fixture_with_replies();
        visible_group(&mut c);
        c.state.connection_phase = ConnectionPhase::Synchronized;
        let (gateway, mut wire, task) = GatewayHandle::offline_recorder(SafetyGate::default());
        c.gateway = Some(gateway.clone());
        for number in 1000..1000 + REQUEST_HISTORY_LIMIT {
            c.observed_calls.history.insert(number.to_string(), Discovery::Uncertain);
        }
        c.advance_call_discovery();
        assert!(c.visible_call_discovery_uncertain() && wire.try_recv().is_err());
        c.fresh_call_discovery_transport();
        c.observed_calls.records.entry("20".into()).or_default().queries.extend(0..UNANSWERED_LIMIT as u64);
        c.advance_call_discovery();
        assert!(c.visible_call_discovery_uncertain() && wire.try_recv().is_err());
        c.fresh_call_discovery_transport();
        emitted_query(&mut c, &mut replies, &mut wire).await;
        assert_eq!(c.observed_calls.history.len(), 1);
        gateway.stop(); task.await.unwrap();
    }
    #[tokio::test]
    async fn discovery_capacity_never_aborts_normal_offline_chat_navigation_or_hides_cached_messages() {
        for authority_full in [false,true] {
            let (mut c,_,replies)=Controller::test_fixture_with_replies();visible_group(&mut c);
            if authority_full {
                for number in 100..100+RECORD_LIMIT {
                    let channel=number.to_string();let message=(number+1000).to_string();
                    c.dispatch("CALL_CREATE",json!({"channel_id":channel,"message_id":message,"voice_states":[],"ringing":[]})).await.unwrap();
                    c.dispatch("CALL_DELETE",json!({"channel_id":channel})).await.unwrap();
                }
            } else {
                for number in 1000..1000+REQUEST_HISTORY_LIMIT {c.observed_calls.history.insert(number.to_string(), Discovery::Uncertain);}
            }
            c.cache.replace("20",vec![ChatMessage{id:"100".into(),channel_id:"20".into(),content:"Synthetic cached conversation".into(),..Default::default()}]);
            c.state.connection_phase=ConnectionPhase::Cooldown;
            c.select_channel("20").unwrap();
            assert_eq!(c.state.selected_channel_id,"20");assert_eq!(c.state.view,"chat");
            assert_eq!(c.state.messages[0].content,"Synthetic cached conversation");
            assert!(c.visible_call_discovery_uncertain());
            assert!(c.api.is_none()&&c.media.is_none()&&c.observed_calls.flight.is_none()&&replies.is_empty());
        }
    }
    #[tokio::test]
    async fn returning_to_the_active_call_navigates_without_starting_a_connection() {
        let (mut c, _, replies) = Controller::test_fixture_with_replies();
        visible_group(&mut c);
        c.state.connection_phase = ConnectionPhase::Cooldown;
        c.state.voice_connected = true;
        c.voice_channel = "20".into();
        c.voice_attempt = 7;
        c.state.selected_guild_id = "50".into();
        c.state.selected_channel_id = "51".into();
        let mut action = UiAction::id("return-active-call", "20");
        action.channel_id = c.generation.to_string();
        action.extra = "6".into();
        c.act(action.clone()).await.unwrap();
        assert_eq!(c.state.selected_channel_id, "51");
        action.extra = "7".into();
        c.act(action).await.unwrap();
        assert_eq!(c.state.selected_channel_id, "20");
        assert!(c.state.selected_guild_id.is_empty() && c.state.voice_connected);
        assert_eq!(c.voice_channel, "20");
        assert_eq!(c.voice_attempt, 7);
        assert!(c.media.is_none() && c.gateway.is_none() && replies.is_empty());
    }
    #[tokio::test]
    async fn remote_departure_publishes_without_local_voice_and_local_departure_cannot_be_resurrected() {
        let (mut c,_) = Controller::test_fixture();visible_group(&mut c);
        c.dispatch("CALL_CREATE",json!({"channel_id":"20","message_id":"100","ringing":[],
            "voice_states":[{"user_id":"1","channel_id":"20"},{"user_id":"2","channel_id":"20"}]})).await.unwrap();
        c.local_call_departure("20");
        c.dispatch("CALL_UPDATE",json!({"channel_id":"20","message_id":"100",
            "voice_states":[{"user_id":"1"},{"user_id":"2"}]})).await.unwrap();
        assert_eq!(c.state.incoming_calls[0].participants.iter().map(|p|p.id.as_str()).collect::<Vec<_>>(),["2"]);
        c.flush_snapshot(true);
        c.dispatch("VOICE_STATE_UPDATE",json!({"user_id":"2","channel_id":null})).await.unwrap();
        let snapshot=c.latest_snapshot.lock().unwrap().clone().unwrap();
        assert!(snapshot.incoming_calls[0].participants.is_empty() && !snapshot.direct_messages[0].has_active_call);
    }
    fn navigation(c: &Controller, kind: &str) -> UiAction {
        UiAction {kind:kind.into(),channel_id:c.state.selected_channel_id.clone(),extra:json!({"navigationContext":{
            "account":c.me(),"generation":c.generation,"guild":c.state.selected_guild_id,"view":c.state.view}}).to_string(),..Default::default()}
    }
    #[tokio::test]
    async fn ram_log_roundtrip_restores_live_cache_and_ignores_old_return_and_lost_permission() {
        let (mut c,_) = Controller::test_fixture();visible_group(&mut c);
        c.cache.replace("20",vec![ChatMessage {id:"100".into(),channel_id:"20".into(),content:"Synthetic live".into(),..Default::default()}]);
        c.refresh_messages();
        c.act(navigation(&c,"history")).await.unwrap();
        assert_eq!(c.state.view,"history");assert_eq!(c.state.selected_channel_id,"20");
        let old=navigation(&c,"return-chat");c.act(old.clone()).await.unwrap();
        assert_eq!(c.state.view,"chat");assert_eq!(c.state.messages[0].content,"Synthetic live");
        c.state.selected_channel_id="21".into();c.act(old).await.unwrap();assert_eq!(c.state.selected_channel_id,"21");
        c.state.selected_channel_id="20".into();c.act(navigation(&c,"history")).await.unwrap();
        c.state.channel_access.can_read_history=false;
        assert!(c.act(navigation(&c,"return-chat")).await.is_err());assert_eq!(c.state.view,"history");
    }
    #[tokio::test]
    async fn opening_ram_log_during_initial_load_retains_fresh_offline_demand() {
        let (mut c,_,replies) = Controller::test_fixture_with_replies();visible_group(&mut c);
        c.state.connection_phase=ConnectionPhase::Cooldown;c.loading_channel="20".into();
        c.act(navigation(&c,"history")).await.unwrap();
        assert!(c.loading_channel.is_empty());
        c.act(navigation(&c,"return-chat")).await.unwrap();
        assert_eq!(c.state.view,"chat");assert_eq!(c.state.selected_channel_id,"20");
        assert!(replies.is_empty() && c.ram_history_reload.is_none());
        c.sync_transport_gate();assert!(replies.is_empty(),"offline return never admits HTTP");
    }
    #[tokio::test]
    async fn valid_empty_cache_returns_locally_but_an_evicted_page_retains_ordinary_offline_demand() {
        let (mut c,_,replies)=Controller::test_fixture_with_replies();visible_group(&mut c);
        c.cache.replace("20",vec![]);
        c.act(navigation(&c,"history")).await.unwrap();
        c.act(navigation(&c,"return-chat")).await.unwrap();
        assert_eq!(c.state.view,"chat");assert!(replies.is_empty());
        c.act(navigation(&c,"history")).await.unwrap();
        for channel in ["21","22","23"] {c.cache.replace(channel,vec![]);}
        c.state.connection_phase=ConnectionPhase::Cooldown;
        c.act(navigation(&c,"return-chat")).await.unwrap();
        assert_eq!(c.state.selected_channel_id,"20");assert_eq!(c.state.view,"chat");
        assert!(replies.is_empty() && !c.cache.contains_channel("20"));
    }
}
#[derive(Default)]
struct Record {
    message: String,
    deleted: bool,
    confirmed: bool,
    revision: u64,
    departed_locally: bool,
    query_floor: Option<u64>,
    queries: VecDeque<u64>,
    touched: u64,
}
struct Flight {
    channel: String,
    token: u64,
    event_seen: bool,
    deadline: Option<Instant>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Discovery {
    Confirmed,
    Pending,
    Uncertain,
}
#[derive(Default)]
pub(super) struct Observations {
    records: HashMap<String, Record>,
    flight: Option<Flight>,
    sequence: u64,
    book_clock: u64,
    // Keep exact session-local admission history even when a record is evicted.
    history: HashMap<String, Discovery>,
    cancel: tokio_util::sync::CancellationToken,
}
impl Controller {
    fn recyclable_call_record(&self) -> Option<String> {
        self.observed_calls.records.iter().filter(|(channel, record)| {
            record.message.is_empty() && !record.departed_locally && record.queries.is_empty()
                && !self.state.incoming_calls.iter().any(|call| call.channel_id == channel.as_str())
                && self.observed_calls.flight.as_ref().is_none_or(|flight| flight.channel != channel.as_str())
        }).min_by_key(|(_, record)| record.touched).map(|(channel, _)| channel.clone())
    }
    fn ensure_call_record(&mut self, channel: &str) -> bool {
        if !self.observed_calls.records.contains_key(channel) && self.observed_calls.records.len() >= RECORD_LIMIT {
            // Real call identities, departures and unanswered reads retain their guard.
            let Some(disposable) = self.recyclable_call_record() else { return false; };
            self.observed_calls.records.remove(&disposable);
        }
        self.observed_calls.book_clock = self.observed_calls.book_clock.wrapping_add(1);
        self.observed_calls.records.entry(channel.into()).or_default().touched = self.observed_calls.book_clock;
        true
    }
    fn visible_private_call_channel(&self) -> Option<&str> {
        let channel = self.state.selected_channel_id.as_str();
        (self.state.signed_in && self.state.view == "chat" && self.state.selected_guild_id.is_empty()
            && matches!(self.state.selected_channel_kind.as_str(), "dm" | "group")
            && self.state.channel_access.can_view && parsing::valid_id(channel)).then_some(channel)
    }
    pub(super) fn visible_call_discovery_uncertain(&self) -> bool {
        let Some(channel) = self.visible_private_call_channel() else { return false; };
        if self.voice_channel == channel { return false; }
        if self.state.incoming_calls.iter().any(|call| call.channel_id == channel && call.observation_stale) {
            return true;
        }
        match self.observed_calls.history.get(channel) {
            Some(discovery) => *discovery == Discovery::Uncertain,
            None => {
                let record = self.observed_calls.records.get(channel);
                !record.is_some_and(|record| record.confirmed)
                    && (self.observed_calls.history.len() >= REQUEST_HISTORY_LIMIT
                        || record.is_some_and(|record| record.queries.len() >= UNANSWERED_LIMIT)
                        || record.is_none() && self.observed_calls.records.len() >= RECORD_LIMIT
                            && self.recyclable_call_record().is_none())
            }
        }
    }
    pub(super) fn visible_call_discovery_confirmed(&self) -> bool {
        let Some(channel) = self.visible_private_call_channel() else { return false; };
        self.state.connection_phase == ConnectionPhase::Synchronized && !self.transport_suspended()
            && !self.state.incoming_calls.iter().any(|call| call.channel_id == channel && call.observation_stale)
            && (self.observed_calls.history.get(channel) == Some(&Discovery::Confirmed)
                || self.observed_calls.records.get(channel).is_some_and(|record| record.confirmed))
    }
    pub(super) fn suspend_call_discovery(&mut self) {
        self.observed_calls.cancel.cancel();
        self.observed_calls.cancel = tokio_util::sync::CancellationToken::new();
        // RESUMED replays the same session. Its authoritative observations and
        // request budget survive the interruption.
    }
    pub(super) fn fresh_call_discovery_transport(&mut self) {
        // READY_CATALOG belongs only to READY. Old replies and admission
        // history cannot carry over to the new Gateway session.
        self.suspend_call_discovery();
        self.observed_calls.flight = None;
        self.observed_calls.history.clear();
        self.observed_calls.records.retain(|channel, record| {
            record.departed_locally && self.state.incoming_calls.iter().any(|call| call.channel_id == *channel)
        });
        for record in self.observed_calls.records.values_mut() {
            record.confirmed = false;
            record.queries.clear();
            record.query_floor = None;
            record.revision = 0;
        }
        let channels = self.state.incoming_calls.iter().map(|call| call.channel_id.clone()).collect::<Vec<_>>();
        for channel in channels { self.remove_incoming_invitation(&channel); }
        for call in &mut self.state.incoming_calls {
            call.observation_stale = true;
            call.instance_id = 0;
        }
        self.decorate_dms();
        self.publish();
    }
    pub(super) fn advance_call_discovery(&mut self) {
        if self.observed_calls.flight.as_ref().is_some_and(|flight|
            flight.deadline.is_some_and(|deadline| Instant::now() >= deadline))
        {
            let flight = self.observed_calls.flight.take().unwrap();
            self.finish_unconfirmed_call_read(&flight.channel);
        }
        if self.observed_calls.flight.is_some() || self.state.connection_phase != ConnectionPhase::Synchronized
            || self.transport_suspended()
        {
            return;
        }
        let Some(channel) = self.visible_private_call_channel() else { return; };
        if self.voice_channel == channel || self.observed_calls.history.contains_key(channel)
            || self.observed_calls.history.len() >= REQUEST_HISTORY_LIMIT
            || self.observed_calls.records.get(channel).is_some_and(|record|
                record.confirmed || record.queries.len() >= UNANSWERED_LIMIT)
        {
            return;
        }
        let Some(gateway) = self.gateway.clone().filter(|gateway| gateway.is_ready()) else { return; };
        let channel = channel.to_owned();
        if !self.ensure_call_record(&channel) { return; }
        self.observed_calls.sequence = self.observed_calls.sequence.wrapping_add(1).max(1);
        let token = self.observed_calls.sequence;
        let record = self.observed_calls.records.get_mut(&channel).unwrap();
        record.query_floor.get_or_insert(record.revision);
        record.queries.push_back(token);
        self.observed_calls.history.insert(channel.clone(), Discovery::Pending);
        self.observed_calls.flight = Some(Flight { channel: channel.clone(), token, event_seen: false, deadline: None });
        let cancel = self.observed_calls.cancel.child_token();
        let mut done = UiAction::id("__call-discovered", &channel);
        done.extra = token.to_string();
        self.launch(done, None, async move {
            if cancel.is_cancelled() { return Ok(json!({"notSent":true})); }
            let result = tokio::select! { biased;
                _ = cancel.cancelled() => return Ok(json!({})),
                result = gateway.send(GatewayCommand::CallConnect { channel_id: channel }) => result,
            };
            Ok(match result {
                Ok(()) => json!({"written":true}),
                Err(error) => json!({"notSent": matches!(error.kind, notdiscord_core::api::ErrorKind::QueueFull)}),
            })
        });
    }
    fn finish_unconfirmed_call_read(&mut self, channel: &str) {
        if self.observed_calls.history.get(channel) == Some(&Discovery::Pending) {
            self.observed_calls.history.insert(channel.into(), Discovery::Uncertain);
            self.publish();
        }
    }
    pub(super) fn complete_call_discovery(&mut self, action: &UiAction, value: &Value) {
        let token = action.extra.parse().ok();
        let Some(flight) = self.observed_calls.flight.as_mut().filter(|flight|
            flight.channel == action.id && Some(flight.token) == token) else { return; };
        if flight.event_seen {
            self.observed_calls.flight = None;
        } else if value["notSent"] == true {
            if let Some(record) = self.observed_calls.records.get_mut(&action.id) {
                record.queries.retain(|query| Some(*query) != token);
                if record.queries.is_empty() { record.query_floor = None; }
            }
            self.observed_calls.flight = None;
            self.finish_unconfirmed_call_read(&action.id);
        } else {
            // A transport error can leave a write with an unknown result. Keep
            // its authority guard and wait the same window for a response.
            flight.deadline = Some(Instant::now() + RESPONSE_WINDOW);
            if value["written"] != true { self.finish_unconfirmed_call_read(&action.id); }
        }
    }
    /// Gateway events carry no query nonce. Retain service message identity so
    /// a delayed query response cannot resurrect a deleted call instance.
    pub(super) fn admit_call_event(&mut self, kind: &str, value: &Value) -> bool {
        let channel = s(value, "channel_id");
        if !parsing::valid_id(&channel) { return false; }
        if !self.ensure_call_record(&channel) {
            self.record_call_authority(&channel, false);
            self.publish();
            return false;
        }
        let record = self.observed_calls.records.get_mut(&channel).unwrap();
        let message = s(value, "message_id");
        if !message.is_empty() && !parsing::valid_id(&message) {
            if kind == "CALL_CREATE" {
                self.finish_call_query_event(&channel, false);
                self.finish_unconfirmed_call_read(&channel);
            }
            return false;
        }
        let superseded = kind == "CALL_CREATE" && record.query_floor.is_some_and(|floor| floor < record.revision)
            && (message.is_empty() || message == record.message || !record.message.is_empty() && !newer_id(&message, &record.message));
        if superseded {
            self.finish_call_query_event(&channel, false);
            self.finish_unconfirmed_call_read(&channel);
            return false;
        }
        if kind != "CALL_DELETE" && record.deleted {
            if kind != "CALL_CREATE" || (!record.message.is_empty() && !newer_id(&message, &record.message))
                || message.is_empty()
            {
                return false;
            }
            record.deleted = false;
            record.departed_locally = false;
        }
        if !message.is_empty() && !record.message.is_empty() && message != record.message
            && !newer_id(&message, &record.message)
        {
            return false;
        }
        if !message.is_empty() {
            if message != record.message { record.departed_locally = false; }
            record.message = message;
        }
        record.revision = record.revision.wrapping_add(1);
        if kind == "CALL_DELETE" { record.deleted = true; }
        if matches!(kind, "CALL_CREATE" | "CALL_DELETE") { self.finish_call_query_event(&channel, kind == "CALL_DELETE"); }
        true
    }
    pub(super) fn record_call_authority(&mut self, channel: &str, confirmed: bool) {
        if let Some(record) = self.observed_calls.records.get_mut(channel) {
            record.confirmed = confirmed;
        }
        let history = &mut self.observed_calls.history;
        if confirmed && (history.contains_key(channel) || history.len() < REQUEST_HISTORY_LIMIT) {
            history.insert(channel.into(), Discovery::Confirmed);
        } else if !confirmed && history.contains_key(channel) {
            history.insert(channel.into(), Discovery::Uncertain);
        }
    }
    fn finish_call_query_event(&mut self, channel: &str, ended: bool) {
        let token = self.observed_calls.records.get_mut(channel).and_then(|record| {
            let token = record.queries.pop_front();
            if ended { record.queries.clear(); }
            if record.queries.is_empty() { record.query_floor = None; }
            token
        });
        if let Some(flight) = self.observed_calls.flight.as_mut().filter(|flight|
            flight.channel == channel && (ended || Some(flight.token) == token))
        {
            flight.event_seen = true;
            if flight.deadline.is_some() { self.observed_calls.flight = None; }
        }
    }
    pub(super) fn observed_call_roster_delta(&mut self, channel: &str) {
        if let Some(record) = self.observed_calls.records.get_mut(channel) {
            record.revision = record.revision.wrapping_add(1);
        }
    }
    pub(super) fn local_call_departure(&mut self, channel: &str) {
        if channel.is_empty() { return; }
        if let Some(record) = self.observed_calls.records.get_mut(channel) { record.departed_locally = true; }
        let me = self.me();
        for call in self.state.incoming_calls.iter_mut().filter(|call|call.channel_id == channel) {
            call.participants.retain(|person|person.id != me);
            call.call_participants.retain(|person|person.user.id != me);
            call.ringing = false;
        }
    }
    pub(super) fn local_call_join(&mut self, channel: &str) {
        if let Some(record) = self.observed_calls.records.get_mut(channel) { record.departed_locally = false; }
    }
    pub(super) fn locally_left_call(&self, channel: &str) -> bool {
        self.observed_calls.records.get(channel).is_some_and(|record|record.departed_locally)
    }
    pub(super) fn current_navigation_action(&self, action: &UiAction) -> bool {
        let extra: Value = serde_json::from_str(&action.extra).unwrap_or_default();
        let Some(context) = extra.get("navigationContext") else { return true; };
        s(context,"account") == self.me() && context["generation"].as_u64() == Some(self.generation)
            && s(context,"guild") == self.state.selected_guild_id && s(context,"view") == self.state.view
            && action.channel_id == self.state.selected_channel_id
    }
}
