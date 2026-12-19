use super::*;
use crate::controller::loopback_http::LoopbackHttp;
use notdiscord_core::models::ChatLoad;

async fn deliver(
    controller: &mut Controller,
    replies: &mut mpsc::UnboundedReceiver<Completed>,
    kind: &str,
) {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let done = replies.recv().await.expect("actor completion");
            let matched = done.action.kind == kind;
            if controller.accepts(&done) {
                controller.complete(done.action, done.result.unwrap()).await.unwrap();
                if matched { return; }
            }
        }
    }).await.unwrap_or_else(|_| panic!("timed out waiting for {kind}"));
}

#[tokio::test]
async fn guild_voice_loss_home_resume_history_and_scoped_capture() {
    let mut http = LoopbackHttp::start().await;
    let (mut c, _updates, mut replies) = Controller::test_fixture_with_replies();
    c.api = Some(Api::offline_loopback(http.addr()).unwrap());
    let (gateway, mut wire, worker) = GatewayHandle::offline_recorder(c.api.as_ref().unwrap().safety());
    c.gateway = Some(gateway.clone());
    c.state.current_user = Some(Person { id: "100".into(), ..Default::default() });
    c.state.signed_in = true;
    c.state.connection_phase = ConnectionPhase::Synchronized;
    c.state.view = "chat".into();
    c.state.selected_guild_id = "500".into();
    c.state.selected_channel_id = "200".into();
    c.voice_guild = "500".into();
    c.voice_channel = "200".into();
    c.voice_attempt = 7;
    c.voice_started = true;
    c.voice_session = "fixture-session".into();
    c.voice_lifecycle.native_voice = Some(10);
    c.voice_lifecycle.media_epoch = 3;
    c.state.voice_connected = true;
    c.state.voice_encryption_ready = true;
    let started = (chrono::Utc::now() - chrono::Duration::minutes(16)).fixed_offset();
    c.state.call_started_at = Some(started);
    let permissions: u64 = (1<<9) | (1<<10) | (1<<16) | (1<<20) | (1<<21);
    c.guild_raw = json!({"id":"500","roles":[{"id":"500","permissions":permissions.to_string()}]});
    c.guild_acl = Some(GuildAccess::from_values(&c.guild_raw, &json!({}), &c.me()));
    c.channels.insert("200".into(), json!({"id":"200","guild_id":"500","type":2,"permission_overwrites":[]}));
    c.state.direct_messages.push(NavItem { id:"700".into(), kind:"dm".into(), ..Default::default() });
    c.last_private_channel = "700".into();
    let (media, calls) = MediaBridge::fake(|command, args| match command {
        "suspendVoice" => Ok(json!({"suspended":true,"mediaSession":args["mediaSession"]})),
        "resumeVoice" => Ok(json!({"admitted":true,"mediaSession":args["mediaSession"],"generation":1})),
        "listSources" => Ok(json!([{"id":"screen-fixture","name":"Screen","type":"screen","pid":0}])),
        "listCameras" => Ok(json!([{"id":"camera-fixture","name":"Camera"}])),
        "startCamera" => {
            assert_eq!(args["deviceId"], "camera-fixture");
            Ok(json!({"state":"active"}))
        }
        _ => Ok(json!({})),
    });
    c.media = Some(media);
    c.refresh_call();

    c.media_event(json!({"event":"voiceState","mediaSession":10,"state":"interrupted",
        "transportGeneration":0,"transportReady":true,"encryptionReady":false,
        "resumeEligible":true,"retainedNative":true,"reason":{"code":"VOICE_SOCKET_NETWORK"}})).await.unwrap();
    c.act(UiAction::id("guild", "")).await.unwrap();
    assert_eq!(c.state.selected_channel_id, "700");
    assert_eq!(c.state.chat_load, ChatLoad::Loading);
    for _ in 0..12 {
        c.tick_voice_recovery().await.unwrap();
        tokio::task::yield_now().await;
    }
    // A healthy Gateway admits chat even before voice has resumed.
    let meta = http.next().await;
    assert_eq!(meta.path, "/api/v9/channels/700");
    meta.reply(200, json!({"id":"700","type":1,"recipients":[{"id":"101","username":"peer"}]}));
    deliver(&mut c, &mut replies, "__view-read").await;
    let history = http.next().await;
    assert!(history.path.starts_with("/api/v9/channels/700/messages?"));
    history.reply(200, json!([{"id":"901","channel_id":"700","content":"history during recovery",
        "timestamp":"2026-12-02T12:00:00Z","author":{"id":"101","username":"peer"}}]));
    deliver(&mut c, &mut replies, "__view-read").await;
    assert_eq!(c.state.chat_load, ChatLoad::Loaded);
    assert_eq!(c.state.messages[0].content, "history during recovery");
    let connected = json!({"event":"voiceState","mediaSession":10,"state":"connected",
        "transportGeneration":1,"transportReady":true,"encryptionReady":true,"cameraAvailable":true});
    let mut stale = connected.clone();
    stale["transportGeneration"] = json!(0);
    c.media_event(stale).await.unwrap();
    assert!(!c.state.voice_encryption_ready);
    c.media_event(connected).await.unwrap();
    c.tick_voice_recovery().await.unwrap();
    assert!(c.state.voice_encryption_ready);
    assert_eq!(c.state.call_started_at, Some(started));
    assert_eq!((c.voice_attempt, c.voice_lifecycle.native_voice), (7, Some(10)));

    assert!(http.try_next().is_none());
    assert_eq!(c.state.chat_load, ChatLoad::Loaded);
    assert_eq!(c.state.messages[0].content, "history during recovery");
    assert_eq!(c.state.call_channel_id, "200");

    c.act(UiAction::new("share")).await.unwrap();
    let old = c.state.call_source_picker.as_ref().unwrap().scope.clone();
    deliver(&mut c, &mut replies, "__voice-data").await;
    c.act(UiAction::new("toggle-camera")).await.unwrap();
    let current = c.state.call_source_picker.as_ref().unwrap().scope.clone();
    assert_eq!(current.channel, "200");
    assert_ne!(old.opening, current.opening);
    deliver(&mut c, &mut replies, "__voice-data").await;
    let mut obsolete = UiAction::id("start-share", "screen-fixture");
    obsolete.channel_id = old.channel.clone();
    obsolete.extra = serde_json::to_string(&old).unwrap();
    c.act(obsolete).await.unwrap();
    let actions = crate::ui::NotDiscordUi::confirm_fixture_camera(&c.state, "Camera");
    let confirm = actions.last().unwrap().clone();
    assert_eq!(confirm.kind, "start-camera");
    assert_eq!(confirm.id, "camera-fixture");
    assert_eq!(confirm.channel_id, "200");
    for preview in &actions[..actions.len()-1] {
        assert_eq!(preview.kind, "call-source-preview");
        c.act(preview.clone()).await.unwrap();
    }
    c.act(confirm.clone()).await.unwrap();
    c.act(confirm).await.unwrap();
    deliver(&mut c, &mut replies, "__voice-camera").await;
    assert!(c.state.call_source_picker.is_none());
    assert_eq!(c.state.selected_channel_id, "700");
    let counts = calls.lock().unwrap().clone();
    for command in ["listSources", "listCameras", "startCamera", "resumeVoice"] {
        assert_eq!(counts.iter().filter(|entry| *entry == command).count(), 1, "{command}");
    }
    assert!(!counts.iter().any(|cmd| matches!(cmd.as_str(), "startShare" | "connectVoice")));
    while let Ok(packet) = wire.try_recv() {
        if packet["op"] == 4 { assert_eq!(packet["d"]["channel_id"], "200"); }
        assert_ne!(packet["op"], 18);
    }
    gateway.stop();
    drop(c);
    tokio::time::timeout(Duration::from_secs(3), worker).await.unwrap().unwrap();
}
