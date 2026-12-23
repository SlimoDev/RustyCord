//! Explicit, confirmed edits to the current account's global profile.
use super::*;

const PENDING: &str = "profile-editor-pending";
const FIELDS: [&str; 5] = [
    "global_name",
    "pronouns",
    "accent_color",
    "avatar",
    "banner",
];
const IMAGE_LIMIT: usize = 2 * 1024 * 1024;

fn verify_owner(response: &Value, owner: &str) -> Result<(), String> {
    let ids = [
        response.get("id"),
        response.get("user_id"),
        response["user"].get("id"),
        response["user_profile"].get("user_id"),
    ];
    if ids
        .into_iter()
        .flatten()
        .any(|value| value.as_str() != Some(owner))
    {
        return Err("El servicio devolvió otro perfil.".into());
    }
    Ok(())
}

fn valid_text(key: &str, value: &Value) -> bool {
    value.as_str().is_some_and(|text| {
        !text.chars().any(char::is_control)
            && match key {
                "global_name" => !text.trim().is_empty() && text.chars().count() <= 32,
                "pronouns" => text.chars().count() <= 40,
                _ => false,
            }
    })
}

fn valid_color(value: &Value) -> bool {
    value.as_u64().is_some_and(|color| color <= 0xff_ffff)
}

fn image_hash(value: &Value) -> bool {
    value.as_str().is_some_and(|hash| {
        let hash = hash.strip_prefix("a_").unwrap_or(hash);
        hash.len() == 32 && hash.bytes().all(|b| b.is_ascii_hexdigit())
    })
}

// Project only the allowlisted fields. The account response may also contain
// private details and must never be sent wholesale to a view or to diagnostics.
fn confirmed_field<'a>(response: &'a Value, key: &str) -> Option<&'a Value> {
    let account = &response["user"];
    let profile = &response["user_profile"];
    let value = match key {
        "global_name" | "avatar" => account.get(key),
        "pronouns" | "banner" => profile.get(key).or_else(|| account.get(key)),
        "accent_color" => account.get(key).or_else(|| profile.get(key)),
        _ => return None,
    }
    .or_else(|| response.get(key))?;
    (value.is_null()
        || match key {
            "global_name" | "pronouns" => valid_text(key, value),
            "avatar" | "banner" => image_hash(value),
            "accent_color" => valid_color(value),
            _ => false,
        })
    .then_some(value)
}

fn editor_data(profile: &Value, settings: Option<&Value>) -> Value {
    let mut data = json!({});
    if let Some(bio) = confirmed_bio(profile) {
        data["bio"] = Value::String(bio);
    }
    for key in FIELDS {
        if let Some(value) = confirmed_field(profile, key) {
            data[key] = value.clone();
        }
    }
    if let Some(tier) = profile
        .get("premium_type")
        .or_else(|| profile["user"].get("premium_type"))
        .and_then(Value::as_u64)
        .filter(|tier| *tier <= 3)
    {
        data["premium_type"] = json!(tier);
    }
    if let Some(status) = settings.and_then(confirmed_status) {
        data["custom_status"] = status;
    } else {
        data["status_error"] = json!("No se pudo consultar el estado. Recarga para editarlo.");
    }
    data
}

// Only accept the editor's bounded, re-encoded static crops. Never accept
// file paths, links or a caller-supplied account PATCH with extra fields.
fn valid_crop(key: &str, value: &Value) -> bool {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let Some(encoded) = value
        .as_str()
        .and_then(|s| s.strip_prefix("data:image/png;base64,"))
    else {
        return false;
    };
    let Ok(bytes) = STANDARD.decode(encoded) else {
        return false;
    };
    let dimensions = if key == "avatar" {
        (512, 512)
    } else {
        (960, 384)
    };
    bytes.len() <= IMAGE_LIMIT
        && bytes.starts_with(b"\x89PNG\r\n\x1a\n")
        && image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Png)
            .into_dimensions()
            .ok()
            == Some(dimensions)
}

fn field_patch(text: &str, premium: Option<i32>) -> Result<(&'static str, Value), String> {
    if text.len() > IMAGE_LIMIT.div_ceil(3) * 4 + 128 {
        return Err("El archivo de imagen supera el límite local.".into());
    }
    let body: Value = serde_json::from_str(text).map_err(|_| "Cambio de perfil no válido.")?;
    let Some(key) = FIELDS.into_iter().find(|k| body.get(*k).is_some()) else {
        return Err("Campo de perfil no permitido.".into());
    };
    let value = &body[key];
    if body.as_object().is_none_or(|map| map.len() != 1)
        || !(value.is_null()
            || match key {
                "global_name" | "pronouns" => valid_text(key, value),
                "accent_color" => valid_color(value),
                "avatar" | "banner" => valid_crop(key, value),
                _ => false,
            })
    {
        return Err("El valor del perfil no es válido.".into());
    }
    if key == "banner" && !value.is_null() && premium.is_some_and(|tier| tier != 2) {
        return Err("El banner de imagen requiere Discord Nitro.".into());
    }
    Ok((key, body))
}

async fn execute_field<F, R>(owner: &str, key: &str, body: Value, mut request: F) -> Reply
where
    F: FnMut(Method, String, Option<Value>) -> R,
    R: std::future::Future<Output = Reply>,
{
    let account = matches!(key, "global_name" | "avatar");
    let path = if account {
        "users/@me"
    } else {
        "users/@me/profile"
    };
    let image = matches!(key, "avatar" | "banner");
    let clear = body[key].is_null();
    let expected = (!image).then(|| body[key].clone());
    let mut response = request(Method::PATCH, path.into(), Some(body)).await?;
    verify_owner(&response, owner)?;
    let unconfirmed = "Discord no confirmó el cambio. Recarga el perfil antes de reintentarlo.";
    if confirmed_field(&response, key).is_none() {
        // A single read is allowed only after a successful, partial PATCH.
        let path = if account {
            path.into()
        } else {
            format!("users/{owner}/profile")
        };
        response = request(Method::GET, path, None)
            .await
            .map_err(|_| unconfirmed)?;
        verify_owner(&response, owner)?;
    }
    let confirmed = confirmed_field(&response, key).ok_or(unconfirmed)?;
    let matches = match expected {
        None => confirmed.is_null() == clear,
        Some(requested) if key == "pronouns" => {
            confirmed.as_str().unwrap_or_default() == requested.as_str().unwrap_or_default()
        }
        Some(requested) => *confirmed == requested,
    };
    if !matches {
        return Err(unconfirmed.into());
    }
    Ok(json!({(key):confirmed}))
}

fn confirmed_bio(value: &Value) -> Option<String> {
    let value = value
        .get("user_profile")
        .and_then(|v| v.get("bio"))
        .or_else(|| value.get("bio"))
        .or_else(|| value.get("user").and_then(|v| v.get("bio")))?;
    if value.is_null() {
        Some(String::new())
    } else {
        value.as_str().map(str::to_owned)
    }
}
fn confirmed_status(value: &Value) -> Option<Value> {
    let status = value.get("custom_status")?;
    if status.is_null() {
        Some(Value::Null)
    } else if status.is_object()
        && status
            .get("text")
            .is_none_or(|v| v.is_string() || v.is_null())
        && (status.get("text").is_some()
            || status.get("emoji_id").is_some()
            || status.get("emoji_name").is_some())
    {
        Some(status.clone())
    } else {
        None
    }
}
fn status_body(text: &str, extra: &str) -> Result<Value, String> {
    if text.chars().count() > 128 {
        return Err("El estado supera 128 caracteres.".into());
    }
    let extra: Value = serde_json::from_str(extra).unwrap_or(Value::Null);
    let mut body = json!({"text":text,"expires_at":null});
    if let Some(id) = extra
        .get("emoji_id")
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
    {
        if !parsing::valid_id(id) {
            return Err("Emoji de estado no válido.".into());
        }
        body["emoji_id"] = id.into();
    }
    if let Some(name) = extra
        .get("emoji_name")
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
    {
        if name.chars().count() > 64 || name.chars().any(char::is_control) {
            return Err("Emoji de estado no válido.".into());
        }
        body["emoji_name"] = name.into();
    }
    Ok(
        if text.is_empty() && body.get("emoji_id").is_none() && body.get("emoji_name").is_none() {
            Value::Null
        } else {
            body
        },
    )
}

async fn execute_edit<F, R>(
    owner: &str,
    bio: bool,
    text: String,
    extra: String,
    mut request: F,
) -> Reply
where
    F: FnMut(Method, String, Option<Value>) -> R,
    R: std::future::Future<Output = Reply>,
{
    let body = if bio {
        if text.encode_utf16().count() > 190 {
            return Err("La biografía supera 190 caracteres.".into());
        }
        json!({"bio":text})
    } else {
        json!({"custom_status":status_body(&text, &extra)?})
    };
    let path = if bio {
        "users/@me/profile"
    } else {
        "users/@me/settings"
    };
    let mut response = request(Method::PATCH, path.into(), Some(body)).await?;
    verify_owner(&response, owner)?;
    let complete = if bio {
        confirmed_bio(&response).is_some()
    } else {
        confirmed_status(&response).is_some()
    };
    if !complete {
        response = request(Method::GET, if bio {format!("users/{owner}/profile")} else {path.into()}, None).await.map_err(|error|format!("El cambio se envió, pero no se pudo confirmar. Recarga antes de reintentar. {error}"))?;
        verify_owner(&response, owner)?;
    }
    if bio {
        confirmed_bio(&response)
            .map(|bio| json!({"bio":bio}))
            .ok_or_else(|| {
                "El servicio no confirmó la biografía. Recarga antes de reintentar.".into()
            })
    } else {
        confirmed_status(&response)
            .map(|status| json!({"custom_status":status}))
            .ok_or_else(|| "El servicio no confirmó el estado. Recarga antes de reintentar.".into())
    }
}

impl Controller {
    fn apply_confirmed_field(&mut self, owner: &str, data: &Value) {
        if let Some(profile) = self
            .state
            .profile_details
            .as_mut()
            .filter(|p| p.user.id == owner && !p.is_webhook)
        {
            if let Some(pronouns) = confirmed_field(data, "pronouns") {
                profile.pronouns = pronouns.as_str().unwrap_or_default().into();
            }
            if let Some(banner) = confirmed_field(data, "banner") {
                profile.banner_hash = banner.as_str().map(str::to_owned);
            }
            if let Some(color) = confirmed_field(data, "accent_color") {
                profile.accent_color = color.as_u64().map(|v| v as u32);
            }
        }

        let name = confirmed_field(data, "global_name");
        let avatar = confirmed_field(data, "avatar");
        if name.is_none() && avatar.is_none() {
            return;
        }
        let Some(mut me) = self.state.current_user.clone().filter(|p| p.id == owner) else {
            return;
        };
        if let Some(name) = name {
            me.display_name = name.as_str().unwrap_or_default().into();
            me.name = if me.display_name.is_empty() {
                me.username.clone()
            } else {
                me.display_name.clone()
            };
        }
        if let Some(avatar) = avatar {
            me.avatar_url = parsing::person(&json!({"id":owner,"avatar":avatar})).avatar_url;
        }
        self.remember(me.clone());
        self.state.current_user = Some(me.clone());
        let update = |person: &mut Person| {
            if person.id != owner {
                return;
            }
            if name.is_some() {
                person.display_name.clone_from(&me.display_name);
                person.name.clone_from(&me.name);
            }
            if avatar.is_some()
                && !person
                    .avatar_url
                    .as_deref()
                    .is_some_and(|url| url.contains("/guilds/"))
            {
                person.avatar_url.clone_from(&me.avatar_url);
            }
        };
        let state = &mut self.state;
        for person in state
            .profile_user
            .iter_mut()
            .chain(state.profile_details.iter_mut().map(|p| &mut p.user))
            .chain(state.search_people.iter_mut())
            .chain(state.call_participants.iter_mut().map(|p| &mut p.user))
            .chain(state.guild_voice_members.iter_mut().map(|p| &mut p.user))
            .chain(state.group_members.iter_mut().map(|p| &mut p.user))
            .chain(state.guild_members.iter_mut().map(|p| &mut p.user))
        {
            update(person);
        }
        for message in state.messages.iter_mut() {
            if message.webhook_id.is_empty() {
                update(&mut message.author);
            }
            if let Some(author) = message
                .reply_preview
                .as_mut()
                .and_then(|r| r.author.as_mut())
            {
                update(author);
            }
        }
    }

    pub(super) fn profile_editor_action(&mut self, mut action: UiAction) -> Result<bool, String> {
        if !matches!(
            action.kind.as_str(),
            "profile-editor-load" | "save-profile-bio" | "custom-status" | "save-profile-field"
        ) {
            return Ok(false);
        }
        let api = self.api()?;
        let owner = self.me();
        Self::valid(&owner)?;
        if action.channel_id != owner
            || action.id.is_empty()
            || (action.kind == "save-profile-field" && action.extra != owner)
        {
            return Err("Vuelve a abrir el editor de tu cuenta actual.".into());
        }
        if self.request_versions.contains_key(PENDING) {
            return Err(
                "Ya hay una operación de perfil en curso. Espera a su confirmación.".into(),
            );
        }
        if action.kind == "profile-editor-load" {
            self.request_versions.insert(PENDING.into(), 1);
            action.kind = "__profile-editor-load".into();
            self.launch(action, None, async move {
                let result = async {
                    let profile = api
                        .get_once(&format!("users/{owner}/profile"))
                        .await
                        .map_err(|e| e.to_string())?;
                    verify_owner(&profile, &owner)?;
                    let settings = api.get_once("users/@me/settings").await.ok();
                    Ok::<_, String>(editor_data(&profile, settings.as_ref()))
                }
                .await;
                Ok(match result {
                    Ok(value) => json!({"owner":owner,"value":value}),
                    Err(error) => json!({"owner":owner,"error":error}),
                })
            });
            return Ok(true);
        }
        let field = action.kind == "save-profile-field";
        let bio = action.kind == "save-profile-bio";
        if bio && action.text.encode_utf16().count() > 190 {
            return Err("La biografía supera 190 caracteres.".into());
        }
        if !bio && !field {
            status_body(&action.text, &action.extra)?;
        }
        self.request_versions.insert(PENDING.into(), 1);
        let text = std::mem::take(&mut action.text);
        let extra = std::mem::take(&mut action.extra);
        let premium = self.state.upload_limit.premium_type;
        action.kind = if field {
            "__profile-field"
        } else if bio {
            "__profile-bio"
        } else {
            "__profile-status"
        }
        .into();
        self.launch(action, None, async move {
            let request = move |method: Method, path: String, body: Option<Value>| {
                let api = api.clone();
                async move {
                    if method == Method::GET {
                        api.get_once(&path).await
                    } else {
                        api.request(method, &path, body).await
                    }
                    .map_err(|e| e.to_string())
                }
            };
            let (kind, result) = if field {
                match field_patch(&text, premium) {
                    Ok((key, body)) => {
                        drop(text);
                        (key, execute_field(&owner, key, body, request).await)
                    }
                    Err(error) => ("field", Err(error)),
                }
            } else {
                (
                    if bio { "bio" } else { "status" },
                    execute_edit(&owner, bio, text, extra, request).await,
                )
            };
            Ok(match result {
                Ok(value) => json!({"owner":owner,"kind":kind,"value":value}),
                Err(error) => json!({"owner":owner,"kind":kind,"error":error}),
            })
        });
        Ok(true)
    }
    pub(super) fn profile_editor_complete(&mut self, action: &UiAction, value: &Value) -> bool {
        if !matches!(
            action.kind.as_str(),
            "__profile-editor-load" | "__profile-bio" | "__profile-status" | "__profile-field"
        ) {
            return false;
        }
        let loading = action.kind == "__profile-editor-load";
        let bio = action.kind == "__profile-bio";
        let field = action.kind == "__profile-field";
        if s(value, "owner") != self.me() {
            return true;
        }
        self.request_versions.remove(PENDING);
        if value.get("error").is_none() && !loading {
            let me = self.me();
            // A profile GET begun before this save must not restore old fields.
            if self
                .state
                .profile_user
                .as_ref()
                .is_some_and(|user| user.id == me)
            {
                self.next_request("profile");
            }
            if field {
                self.apply_confirmed_field(&me, &value["value"]);
            } else if bio {
                if let Some(profile) = self
                    .state
                    .profile_details
                    .as_mut()
                    .filter(|p| p.user.id == me)
                {
                    profile.bio = s(&value["value"], "bio");
                }
            } else {
                let status = &value["value"]["custom_status"];
                let mut presence = self
                    .state
                    .user_presences
                    .get(&me)
                    .cloned()
                    .unwrap_or_default();
                if presence.status.is_empty() {
                    presence.status = self.state.self_presence.clone();
                }
                presence.custom_status = s(status, "text");
                let emoji = StatusEmoji {
                    id: s(status, "emoji_id"),
                    name: s(status, "emoji_name"),
                    ..Default::default()
                };
                presence.custom_status_emoji =
                    (!emoji.id.is_empty() || !emoji.name.is_empty()).then_some(emoji.clone());
                presence.activities.retain(|a| a.kind != 4);
                if !presence.custom_status.is_empty() || presence.custom_status_emoji.is_some() {
                    presence.activities.push(PresenceActivity {
                        kind: 4,
                        name: "Custom Status".into(),
                        state: presence.custom_status.clone(),
                        emoji: presence.custom_status_emoji.clone(),
                        ..Default::default()
                    });
                }
                self.state
                    .user_presences
                    .insert(me.clone(), presence.clone());
                self.state.presence_version = self.state.presence_version.wrapping_add(1);
                for member in self
                    .state
                    .group_members
                    .iter_mut()
                    .chain(&mut self.state.guild_members)
                {
                    if member.user.id == me {
                        member.custom_status = presence.custom_status.clone();
                        member.custom_status_emoji = presence.custom_status_emoji.clone();
                        member.activities = presence.activities.clone();
                    }
                }
                if let Some(profile) = self
                    .state
                    .profile_details
                    .as_mut()
                    .filter(|p| p.user.id == me)
                {
                    profile.custom_status = presence.custom_status;
                    profile.custom_status_emoji = presence.custom_status_emoji;
                    profile.activities = presence.activities;
                }
                self.decorate_dms();
            }
            self.publish();
        }
        let kind = if loading {
            "load"
        } else if bio {
            "bio"
        } else if field {
            value["kind"].as_str().unwrap_or("field")
        } else {
            "status"
        };
        self.data(if loading {"profile-editor-loaded"} else {"profile-edit-result"},json!({"owner":self.me(),"token":action.id,"kind":kind,"value":value["value"],"error":value["error"]}));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_editor_load_preserves_profile_without_exporting_account_data() {
        let profile = json!({
            "user":{"id":"1","global_name":"Á","email":"fixture@example.invalid","avatar":null},
            "user_profile":{"pronouns":"ella","accent_color":123,"bio":"Bio","banner":null},
            "premium_type":2, "token":"fixture"
        });
        let result = editor_data(&profile, None);
        assert_eq!(result["global_name"], "Á");
        assert_eq!(result["pronouns"], "ella");
        assert_eq!(result["accent_color"], 123);
        assert_eq!(result.get("avatar"), Some(&Value::Null));
        assert!(result.get("custom_status").is_none() && result["status_error"].is_string());
        assert!(!result.to_string().contains("fixture"));
        assert!(verify_owner(&profile, "2").is_err());
    }

    #[test]
    fn profile_fields_reject_extra_or_sensitive_keys_and_untrusted_image_bytes() {
        for body in [
            json!({"username":"different"}),
            json!({"global_name":"a","email":"b"}),
            json!({"global_name":"x".repeat(33)}),
            json!({"global_name":" "}),
            json!({"pronouns":"a".repeat(41)}),
            json!({"accent_color":16777216}),
            json!({"avatar":"https://example.invalid/x"}),
            json!({"banner":"data:image/png;base64,AAAA"}),
        ] {
            assert!(field_patch(&body.to_string(), Some(2)).is_err());
        }
        for body in [
            json!({"global_name":"友"}),
            json!({"pronouns":""}),
            json!({"accent_color":0}),
            json!({"avatar":null}),
            json!({"banner":null}),
        ] {
            assert_eq!(field_patch(&body.to_string(), Some(0)).unwrap().1, body);
        }
    }

    #[tokio::test]
    async fn field_patch_never_replays_on_unknown_outcome_or_trusts_a_stale_name() {
        let mut attempts = 0;
        let body = json!({"global_name":"Name"});
        let result = execute_field("1", "global_name", body.clone(), |method, path, value| {
            attempts += 1;
            assert_eq!(method, Method::PATCH);
            assert_eq!(path, "users/@me");
            assert_eq!(value, Some(body.clone()));
            std::future::ready(Err("offline".into()))
        })
        .await;
        assert!(result.is_err());
        assert_eq!(attempts, 1);
        let stale = execute_field("1", "global_name", body, |_, _, _| async {
            Ok(json!({"id":"1","global_name":"Old"}))
        })
        .await;
        assert!(stale.is_err());
    }

    #[tokio::test]
    async fn successful_partial_profile_patch_reads_once_and_only_projects_confirmed_field() {
        let body = json!({"pronouns":"ella"});
        let mut attempts = 0;
        let result = execute_field("1", "pronouns", body.clone(), |method, path, _| {
            attempts += 1;
            std::future::ready(Ok(if attempts == 1 {
                assert_eq!(method, Method::PATCH);
                assert_eq!(path, "users/@me/profile");
                json!({})
            } else {
                assert_eq!(method, Method::GET);
                assert_eq!(path, "users/1/profile");
                json!({"user":{"id":"1"},"user_profile":{"pronouns":"ella","bio":"Private"}})
            }))
        })
        .await;
        assert_eq!(attempts, 2);
        assert_eq!(result.unwrap(), body);
    }

    #[tokio::test]
    async fn editor_updates_owner_and_preserves_username_and_unrelated_profile() {
        let (mut c, _) = Controller::test_fixture();
        c.state.current_user = Some(Person {
            id: "10".into(),
            username: "unique".into(),
            ..Default::default()
        });
        c.state.profile_details = Some(ProfileDetails {
            user: Person {
                id: "20".into(),
                name: "Other".into(),
                ..Default::default()
            },
            ..Default::default()
        });
        c.apply_confirmed_field("10", &json!({"global_name":"Visible"}));
        assert_eq!(c.state.current_user.as_ref().unwrap().name, "Visible");
        assert_eq!(c.state.current_user.as_ref().unwrap().username, "unique");
        assert_eq!(c.state.profile_details.as_ref().unwrap().user.name, "Other");
        c.apply_confirmed_field("10", &json!({"global_name":null}));
        assert_eq!(c.people["10"].name, "unique");
    }

    #[tokio::test]
    async fn partial_bio_write_reads_canonical_value_instead_of_echoing_request() {
        let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = calls.clone();
        let result = execute_edit(
            "10",
            true,
            "Requested".into(),
            String::new(),
            move |method, path, body| {
                seen.lock().unwrap().push((method.clone(), path, body));
                async move {
                    Ok(if method == Method::PATCH {
                        json!({})
                    } else {
                        json!({"user_profile":{"bio":"Canonical"}})
                    })
                }
            },
        )
        .await
        .unwrap();
        assert_eq!(result, json!({"bio":"Canonical"}));
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].1, "users/@me/profile");
        assert_eq!(calls[0].2, Some(json!({"bio":"Requested"})));
        assert_eq!(calls[1].0, Method::GET);
        assert_eq!(calls[1].1, "users/10/profile");
    }
    #[tokio::test]
    async fn clear_status_is_confirmed_and_failed_reload_never_echoes_requested_text() {
        let result = execute_edit(
            "10",
            false,
            String::new(),
            String::new(),
            |_, _, body| async move {
                assert_eq!(body, Some(json!({"custom_status":null})));
                Ok(json!({"custom_status":null}))
            },
        )
        .await
        .unwrap();
        assert_eq!(result, json!({"custom_status":null}));
        assert!(
            execute_edit(
                "10",
                true,
                "Pending".into(),
                String::new(),
                |method, _, _| async move {
                    if method == Method::PATCH {
                        Ok(json!({}))
                    } else {
                        Err("offline".into())
                    }
                }
            )
            .await
            .unwrap_err()
            .contains("no se pudo confirmar")
        );
    }
    #[tokio::test]
    async fn confirmed_status_updates_self_profile_only_and_preserves_other_activities() {
        let (mut c, _) = Controller::test_fixture();
        c.state.current_user = Some(Person {
            id: "10".into(),
            ..Default::default()
        });
        c.state.self_presence = "dnd".into();
        c.state.profile_details = Some(ProfileDetails {
            user: Person {
                id: "10".into(),
                ..Default::default()
            },
            ..Default::default()
        });
        c.state.user_presences.insert(
            "10".into(),
            UserPresence {
                activities: vec![PresenceActivity {
                    kind: 0,
                    name: "Game".into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
        );
        assert!(c.profile_editor_complete(
            &UiAction::id("__profile-status", "fixture"),
            &json!({"owner":"10","value":{"custom_status":{"text":"Confirmed","emoji_name":"🙂"}}})
        ));
        assert_eq!(
            c.state.profile_details.as_ref().unwrap().custom_status,
            "Confirmed"
        );
        assert_eq!(c.state.user_presences["10"].activities.len(), 2);
        assert_eq!(c.state.self_presence, "dnd");
    }
    #[tokio::test]
    async fn validation_rejects_overlong_bio_before_any_request() {
        assert!(
            execute_edit(
                "10",
                true,
                "x".repeat(191),
                String::new(),
                |_, _, _| async {
                    panic!("must not request");
                    #[allow(unreachable_code)]
                    Ok(Value::Null)
                }
            )
            .await
            .is_err()
        );
        assert!(status_body(&"x".repeat(129), "").is_err());
    }
    #[tokio::test]
    async fn offline_action_rejection_releases_matching_editor_request_without_api() {
        let (mut controller, updates) = Controller::test_fixture();
        controller.state.current_user = Some(Person {
            id: "10".into(),
            ..Default::default()
        });
        let action = UiAction {
            id: "pending-token".into(),
            kind: "save-profile-bio".into(),
            text: "Draft".into(),
            ..Default::default()
        };
        let error = controller.social_action(action.clone()).await.unwrap_err();
        controller.action_error(&action, error);
        assert!(controller.api.is_none());
        let result = updates
            .try_iter()
            .find_map(|update| {
                if let UiUpdate::Data(kind, value) = update {
                    if kind == "profile-edit-result" {
                        Some(value)
                    } else {
                        None
                    }
                } else {
                    None
                }
            })
            .unwrap();
        assert_eq!(result["token"], "pending-token");
        assert_eq!(result["owner"], "10");
        assert_eq!(result["kind"], "bio");
        assert!(result["error"].is_string());
        assert!(!controller.request_versions.contains_key(PENDING));
    }
}
