use super::*;
use tokio_util::sync::CancellationToken;

impl Controller {
    pub(super) fn start_media_preview(&mut self, kind: CallSourceKind, source: &str, local_call: bool, call_picker: bool) -> Result<(), String> {
        let media = self.media.clone().ok_or("El host multimedia no está disponible.")?;
        if let Some(cancel) = self.voice_lifecycle.call_picker_preview_cancel.take() {
            cancel.cancel();
        }
        self.voice_lifecycle.preview_attempt += 1;
        let token = self.voice_lifecycle.preview_attempt;
        self.voice_lifecycle.selector_preview = !local_call;
        self.voice_lifecycle.local_preview = local_call.then(|| LocalCallPreview {
            attempt: self.voice_attempt, token, kind: kind.as_str().into(), source: source.into(),
            started: Instant::now(), failed: false,
        });
        let cancel = call_picker.then(CancellationToken::new);
        if let Some(cancel) = &cancel {
            self.voice_lifecycle.call_picker_preview_cancel = Some(cancel.clone());
            self.state.call_source_picker.as_mut().unwrap().preview_token = Some(token);
        }
        self.state.call_videos.retain(|video| !video.preview);
        let user = self.me();
        self.state.call_videos.push(CallVideo {
            id: u64::MAX / 2 + token,
            user_id: user.clone(),
            label: "Vista previa".into(),
            kind: kind.as_str().into(),
            local: true,
            preview: true,
            preview_token: Some(token),
            source_id: source.into(),
            view_requested: local_call,
            status: "loading".into(),
            ..Default::default()
        });
        self.publish();
        let command = match kind {
            CallSourceKind::Camera => "startCameraPreview",
            CallSourceKind::Screen => "startScreenPreview",
        };
        let mut done = UiAction::id("__voice-data", "preview-start");
        done.extra = self.meta().to_string();
        let args = json!({"deviceId":source,"sourceId":source,"userId":user,"token":token});
        self.launch(done, None, async move {
            Ok(wrapped(media.command_scoped(command, args, cancel).await))
        });
        Ok(())
    }

    pub(super) fn open_voice_source_picker(&mut self, kind: CallSourceKind) -> Result<(), String> {
        if self.voice_channel.is_empty() || !self.state.voice_connected {
            return Err("Entra a una llamada para seleccionar una fuente.".into());
        }
        if self.state.call_source_picker.as_ref().is_some_and(|picker| {
            picker.scope.kind == kind && self.call_source_scope_current(&picker.scope)
        }) {
            return Ok(());
        }
        self.close_call_source_picker();
        let lifecycle = &mut self.voice_lifecycle;
        lifecycle.call_picker_sequence = lifecycle.call_picker_sequence.wrapping_add(1);
        let scope = CallSourceScope {
            account: self.me(),
            generation: self.generation,
            channel: self.voice_channel.clone(),
            attempt: self.voice_attempt,
            opening: self.voice_lifecycle.call_picker_sequence,
            kind,
        };
        let media = self.media.clone();
        let inventory = if self.require_voice_video().is_err() {
            CallSourceInventory::Denied
        } else if media.is_none() {
            CallSourceInventory::Failed
        } else {
            CallSourceInventory::Loading
        };
        let enumerate = inventory == CallSourceInventory::Loading;
        self.state.call_source_picker = Some(CallSourcePicker {
            scope: scope.clone(),
            inventory,
            preview_token: None,
        });
        self.publish();
        self.flush_snapshot(true);
        if let Some(media) = media.filter(|_| enumerate) {
            let cancel = CancellationToken::new();
            self.voice_lifecycle.call_picker_cancel = Some(cancel.clone());
            let mut done = UiAction::id("__voice-data", "call-source-picker");
            done.extra = self.meta().to_string();
            done.text = serde_json::to_string(&scope).unwrap();
            let command = match kind {
                CallSourceKind::Camera => "listCameras",
                CallSourceKind::Screen => "listSources",
            };
            self.launch(done, None, async move {
                Ok(wrapped(media.command_scoped(command, json!({}), Some(cancel)).await))
            });
        }
        Ok(())
    }

    fn call_source_scope_current(&self, scope: &CallSourceScope) -> bool {
        self.state.voice_connected
            && scope.account == self.me()
            && scope.generation == self.generation
            && scope.channel == self.voice_channel
            && scope.attempt == self.voice_attempt
    }

    pub(super) fn complete_call_source_inventory(&mut self, action: &UiAction, result: Reply) {
        let Ok(scope) = serde_json::from_str::<CallSourceScope>(&action.text) else { return };
        if !self.call_source_scope_current(&scope) {
            return;
        }
        let permitted = self.require_voice_video().is_ok();
        let Some(picker) = self.state.call_source_picker.as_mut().filter(|picker| {
            picker.scope == scope && picker.inventory == CallSourceInventory::Loading
        }) else { return };
        self.voice_lifecycle.call_picker_cancel = None;
        picker.inventory = match result {
            _ if !permitted => CallSourceInventory::Denied,
            Ok(Value::Array(sources)) => CallSourceInventory::Ready(sources.into()),
            Err(error) if inventory_status(&error) == "permission_denied" => CallSourceInventory::Denied,
            _ => CallSourceInventory::Failed,
        };
        self.publish();
    }

    pub(in crate::controller) fn close_call_source_picker(&mut self) {
        if self.state.call_source_picker.is_none() {
            return;
        }
        if let Some(cancel) = self.voice_lifecycle.call_picker_cancel.take() {
            cancel.cancel();
        }
        self.stop_call_picker_preview();
        self.state.call_source_picker = None;
        self.publish();
    }

    pub(super) fn deny_call_source_picker(&mut self) {
        if let Some(picker) = self.state.call_source_picker.as_mut() {
            picker.inventory = CallSourceInventory::Denied;
            if let Some(cancel) = self.voice_lifecycle.call_picker_cancel.take() {
                cancel.cancel();
            }
            self.stop_call_picker_preview();
            self.publish();
        }
    }

    fn stop_call_picker_preview(&mut self) {
        let Some(picker) = self.state.call_source_picker.as_mut() else { return };
        if picker.preview_token.take().is_none() {
            return;
        }
        if let Some(cancel) = self.voice_lifecycle.call_picker_preview_cancel.take() {
            cancel.cancel();
        }
        self.voice_lifecycle.selector_preview = false;
        self.voice_lifecycle.preview_attempt += 1;
        self.state.call_videos.retain(|video| !video.preview);
        if let Some(media) = self.media.clone() {
            let mut done = UiAction::id("__voice-data", "preview-stop");
            done.extra = self.meta().to_string();
            let token = self.voice_lifecycle.preview_attempt;
            self.launch_owned_close(done, async move {
                Ok(wrapped(media.command("stopMediaPreview", json!({"token":token})).await))
            });
        }
        self.publish();
    }

    pub(super) async fn call_source_picker_action(&mut self, action: &UiAction) -> Result<(), String> {
        let Ok(scope) = serde_json::from_str::<CallSourceScope>(&action.extra) else { return Ok(()) };
        if !self.call_source_scope_current(&scope) || action.channel_id != scope.channel {
            return Ok(());
        }
        let Some(picker) = self.state.call_source_picker.as_ref().filter(|picker| picker.scope == scope)
        else { return Ok(()) };
        if action.kind == "call-source-cancel" {
            self.close_call_source_picker();
            self.reconcile_local_call_preview().await?;
            return Ok(());
        }
        if action.kind == "call-source-preview-stop" {
            self.stop_call_picker_preview();
            return Ok(());
        }
        let CallSourceInventory::Ready(sources) = &picker.inventory else { return Ok(()) };
        let Some(source) = sources.iter().find(|source| s(source, "id") == action.id) else { return Ok(()) };
        if action.id.is_empty() || action.id.chars().any(char::is_control) || action.id.len() > 1024 {
            return Ok(());
        }
        if self.require_voice_video().is_err() {
            self.deny_call_source_picker();
            return Ok(());
        }
        if action.kind == "call-source-preview" {
            self.start_media_preview(scope.kind, &action.id, false, true)?;
            return Ok(());
        }
        let kind = if action.kind == "start-camera" { CallSourceKind::Camera } else { CallSourceKind::Screen };
        if kind != scope.kind {
            return Ok(());
        }
        let mut capture = action.clone();
        if kind == CallSourceKind::Screen {
            let mut quality = serde_json::from_str::<Value>(&action.text)
                .ok().filter(Value::is_object).ok_or("Selección de pantalla no válida.")?;
            quality["pid"] = json!(source["pid"].as_u64().unwrap_or_default());
            quality["loopback"] = json!(quality["audio"] == true && quality["loopback"] == true);
            capture.text = quality.to_string();
        }
        self.close_call_source_picker();
        self.start_call_capture(&capture).await
    }
}
