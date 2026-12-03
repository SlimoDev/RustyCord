//! Only full catalogue records prove that a sticker belongs to a source.
use crate::{models::ChatSticker, parsing::valid_id};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

pub const MAX_CATALOGUE_ITEMS: usize = 320;
pub const CATALOGUE_BYTES: usize = 256 * 1024;
pub const MAX_RECENTS: usize = 12;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StickerChoice {
    pub sticker: ChatSticker,
    pub pack: String,
    pub keywords: String,
}

pub fn official_packs_allowed(premium: Option<i32>, external_stickers: bool) -> bool {
    premium == Some(2) && external_stickers
}

fn bounded_text(value: &Value, bytes: usize) -> String {
    let raw = value.as_str().unwrap_or("").trim();
    let mut end = raw.len().min(bytes);
    while !raw.is_char_boundary(end) {
        end -= 1;
    }
    raw[..end].chars().filter(|c| !c.is_control()).collect()
}

fn parse_choice(value: &Value, pack: &str) -> Option<StickerChoice> {
    let id = value["id"].as_str().filter(|id| valid_id(id))?;
    let name = bounded_text(&value["name"], 96);
    let format_type = value["format_type"].as_i64()?;
    if name.is_empty() || !matches!(format_type, 1..=4) {
        return None;
    }
    Some(StickerChoice {
        sticker: ChatSticker {
            id: id.into(),
            name,
            format_type: format_type as i32,
        },
        pack: pack.into(),
        keywords: bounded_text(&value["tags"], 96),
    })
}

fn unique_items<'a>(
    values: impl Iterator<Item = (&'a Value, Option<StickerChoice>)>,
) -> Vec<StickerChoice> {
    let mut by_id = HashMap::new();
    let mut ordered = Vec::new();
    // Count malformed records too. Conflicting duplicates never grant access.
    for (value, item) in values {
        let Some(id) = value["id"].as_str().filter(|id| valid_id(id)) else {
            continue;
        };
        if let std::collections::hash_map::Entry::Vacant(entry) = by_id.entry(id) {
            entry.insert(item);
            ordered.push(id);
        } else {
            by_id.insert(id, None);
        }
    }
    ordered
        .into_iter()
        .filter_map(|id| by_id.remove(id).flatten())
        .take(MAX_CATALOGUE_ITEMS)
        .collect()
}

pub fn guild_choices(value: &Value, guild: &str) -> Result<Vec<StickerChoice>, &'static str> {
    let values = value
        .as_array()
        .filter(|entries| entries.len() <= MAX_CATALOGUE_ITEMS)
        .ok_or("No se pudo confirmar el catálogo de stickers del servidor.")?;
    Ok(unique_items(values.iter().map(|item| {
        let available = item["available"].as_bool() == Some(true)
            && item["type"].as_u64() == Some(2)
            && item
                .get("guild_id")
                .is_none_or(|value| value.as_str() == Some(guild))
            && item
                .get("roles")
                .is_none_or(|value| value.as_array().is_some_and(Vec::is_empty));
        (
            item,
            available
                .then(|| parse_choice(item, "Este servidor"))
                .flatten(),
        )
    })))
}

pub fn official_choices(value: &Value) -> Result<Vec<StickerChoice>, &'static str> {
    let packs = value["sticker_packs"]
        .as_array()
        .filter(|entries| entries.len() <= 32)
        .ok_or("No se pudieron confirmar los packs de stickers.")?;
    let mut total = 0usize;
    for pack in packs {
        let Some(entries) = pack["stickers"].as_array() else {
            return Err("Discord devolvió un pack incompleto.");
        };
        total = total.saturating_add(entries.len());
        if total > 2 * MAX_CATALOGUE_ITEMS {
            return Err("El catálogo supera el límite de stickers.");
        }
    }
    Ok(unique_items(packs.iter().flat_map(|pack| {
        let pack_id = pack["id"].as_str().filter(|id| valid_id(id));
        let name = bounded_text(&pack["name"], 48);
        pack["stickers"]
            .as_array()
            .into_iter()
            .flatten()
            .map(move |item| {
                let available = pack_id.is_some()
                    && item["pack_id"].as_str() == pack_id
                    && item["type"].as_u64() == Some(1)
                    && item
                        .get("available")
                        .is_none_or(|value| value.as_bool() == Some(true))
                    && !name.is_empty();
                (item, available.then(|| parse_choice(item, &name)).flatten())
            })
    })))
}

pub(crate) fn send_body(sticker: &str, nonce: &str) -> Option<Value> {
    (valid_id(sticker) && nonce.len() == 24 && nonce.bytes().all(|b| b.is_ascii_hexdigit())).then(
        || {
            json!({
                "sticker_ids": [sticker],
                "nonce": nonce,
                "enforce_nonce": true,
                "allowed_mentions": crate::mentions::allowed_mentions("", false),
            })
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_messages_and_unavailable_or_conflicting_stickers_do_not_grant_access() {
        let choices = guild_choices(&json!([
            {"id":"1","name":"OK","type":2,"format_type":1,"available":true},
            {"id":"2","name":"Message item","format_type":1},
            {"id":"3","name":"Foreign","guild_id":"50","type":2,"format_type":1,"available":true},
            {"id":"4","name":"Conflict","type":2,"format_type":1,"available":true},
            {"id":"4","name":"Revoked","type":2,"format_type":1,"available":false},
            {"id":"5","name":"Unavailable","type":2,"format_type":1},
            {"id":"6","name":"Role restricted","type":2,"format_type":1,"available":true,"roles":["7"]}
        ]), "49").unwrap();
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].sticker.id, "1");
    }

    #[test]
    fn official_pack_and_entitlement_have_to_match() {
        let choices = official_choices(&json!({"sticker_packs":[{"id":"20","name":"Test","stickers":[
            {"id":"1","name":"Correcto","pack_id":"20","type":1,"format_type":3},
            {"id":"2","name":"Ajeno","pack_id":"21","type":1,"format_type":1},
            {"id":"3","name":"No disponible","pack_id":"20","type":1,"format_type":4,"available":false}
        ]}]})).unwrap();
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].sticker.id, "1");
        assert!(official_packs_allowed(Some(2), true));
        assert!(!official_packs_allowed(Some(2), false));
        for plan in [None, Some(0), Some(1), Some(3)] {
            assert!(!official_packs_allowed(plan, true));
        }
    }

    #[test]
    fn payload_sends_only_the_validated_sticker_and_preserves_nonce() {
        let nonce = "abcdef012345678901234567";
        let body = send_body("41", nonce).unwrap();
        assert_eq!(body["sticker_ids"], json!(["41"]));
        assert_eq!(body["nonce"], nonce);
        assert_eq!(body["enforce_nonce"], true);
        assert_eq!(body["allowed_mentions"]["parse"], json!([]));
        assert!(body.get("content").is_none() && body.get("message_reference").is_none());
        assert!(send_body("../", nonce).is_none());
        assert!(send_body("41", "unvalidated").is_none());
    }
}
