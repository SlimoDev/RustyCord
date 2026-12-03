//! Only full catalogue records prove that a sticker belongs to a source.
use crate::{models::ChatSticker, parsing::valid_id};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;

pub const MAX_CATALOGUE_ITEMS: usize = 320;
pub const CATALOGUE_BYTES: usize = 256 * 1024;
pub const OFFICIAL_CATALOGUE_BYTES: usize = 512 * 1024;
pub const MAX_OBSERVED_GUILD_STICKERS: usize = 320;
const MAX_OFFICIAL_ITEMS: usize = 640;
pub const MAX_RECENTS: usize = 12;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StickerChoice {
    pub sticker: ChatSticker,
    pub pack: String,
    pub keywords: String,
    #[serde(default)]
    pub sendable: bool,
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

fn parse_choice(value: &Value, pack: &str, sendable: bool) -> Option<StickerChoice> {
    let id = value["id"].as_str().filter(|id| valid_id(id))?;
    let name = bounded_text(&value["name"], 96);
    if name.is_empty() {
        return None;
    }
    let format_type = value["format_type"]
        .as_i64()
        .and_then(|value| i32::try_from(value).ok())
        .unwrap_or_default();
    Some(StickerChoice {
        sticker: ChatSticker {
            id: id.into(),
            name,
            format_type,
        },
        pack: pack.into(),
        keywords: bounded_text(&value["tags"], 96),
        sendable: sendable && matches!(format_type, 1..=4),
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
        .collect()
}

pub fn guild_choices(value: &Value, guild: &str) -> Result<Vec<StickerChoice>, &'static str> {
    let values = value
        .as_array()
        .filter(|entries| entries.len() <= MAX_CATALOGUE_ITEMS)
        .ok_or("No se pudo confirmar el catálogo de stickers del servidor.")?;
    Ok(unique_items(values.iter().map(|item| {
        let belongs_to_guild = item["type"].as_u64() == Some(2)
            && item
                .get("guild_id")
                .is_none_or(|value| value.as_str() == Some(guild));
        let sendable = item["available"].as_bool() == Some(true)
            && item
                .get("roles")
                .is_none_or(|value| value.as_array().is_some_and(Vec::is_empty));
        (
            item,
            belongs_to_guild
                .then(|| parse_choice(item, "Este servidor", sendable))
                .flatten(),
        )
    })))
}

pub fn official_choices(value: &Value, can_send: bool) -> Result<Vec<StickerChoice>, &'static str> {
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
        if total > MAX_OFFICIAL_ITEMS {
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
                let belongs_to_pack = pack_id.is_some()
                    && item["pack_id"].as_str() == pack_id
                    && item["type"].as_u64() == Some(1)
                    && !name.is_empty();
                let sendable = can_send
                    && item
                        .get("available")
                        .is_none_or(|value| value.as_bool() == Some(true));
                (
                    item,
                    belongs_to_pack
                        .then(|| parse_choice(item, &name, sendable))
                        .flatten(),
                )
            })
    })))
}

#[derive(Serialize, Deserialize)]
pub struct GuildCatalogue {
    pub id: String,
    pub choices: Vec<StickerChoice>,
}

pub fn ready_guild_catalogues(data: &Value) -> Vec<GuildCatalogue> {
    let mut remaining = MAX_OBSERVED_GUILD_STICKERS;
    let mut result = Vec::new();
    for guild in crate::parsing::items(&data["guilds"]).iter().take(500) {
        let Some(id) = guild["id"].as_str().filter(|id| valid_id(id)) else {
            continue;
        };
        if guild["unavailable"] == true {
            continue;
        }
        let source = guild
            .get("stickers")
            .unwrap_or(&guild["properties"]["stickers"]);
        let Ok(choices) = guild_choices(source, id) else {
            continue;
        };
        if choices.is_empty() || choices.len() > remaining {
            continue;
        }
        remaining -= choices.len();
        result.push(GuildCatalogue {
            id: id.into(),
            choices,
        });
        if remaining == 0 {
            break;
        }
    }
    result
}

pub(crate) fn send_body(sticker: &str, nonce: &str) -> Option<Value> {
    (valid_id(sticker) && nonce.len() == 24 && nonce.bytes().all(|b| b.is_ascii_hexdigit())).then(
        || {
            json!({
                "sticker_ids": [sticker],
                "nonce": nonce,
                "enforce_nonce": true,
                "allowed_mentions": { "parse": [], "replied_user": false },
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
            {"id":"6","name":"Role restricted","type":2,"format_type":1,"available":true,"roles":["7"]},
            {"id":"7","name":"Unknown format","type":2,"format_type":5,"available":true}
        ]), "49").unwrap();
        assert_eq!(
            choices
                .iter()
                .map(|choice| (choice.sticker.id.as_str(), choice.sendable))
                .collect::<Vec<_>>(),
            [("1", true), ("5", false), ("6", false), ("7", false)]
        );
        assert!(choices[3].sticker.preview_url().is_none());
    }

    #[test]
    fn official_pack_and_entitlement_have_to_match() {
        let payload = json!({"sticker_packs":[{"id":"20","name":"Test","stickers":[
            {"id":"1","name":"Correcto","pack_id":"20","type":1,"format_type":3},
            {"id":"2","name":"Ajeno","pack_id":"21","type":1,"format_type":1},
            {"id":"3","name":"No disponible","pack_id":"20","type":1,"format_type":4,"available":false}
        ]}]});
        let cards = |can_send| {
            official_choices(&payload, can_send)
                .unwrap()
                .into_iter()
                .map(|choice| (choice.sticker.id, choice.sendable))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            cards(true),
            [("1".to_owned(), true), ("3".to_owned(), false)]
        );
        assert_eq!(
            cards(false),
            [("1".to_owned(), false), ("3".to_owned(), false)]
        );
        assert!(official_packs_allowed(Some(2), true));
        assert!(!official_packs_allowed(Some(2), false));
        for plan in [None, Some(0), Some(1), Some(3)] {
            assert!(!official_packs_allowed(plan, true));
        }
    }

    #[test]
    fn official_catalogue_retains_later_packs_within_its_own_budget() {
        let packages = (1..=2)
            .map(|pack| {
                json!({
                    "id":pack.to_string(), "name":format!("Pack {pack}"),
                    "stickers":(1..=200).map(|index| json!({
                        "id":(pack * 1_000 + index).to_string(), "name":"Fixture",
                        "type":1, "format_type":3, "pack_id":pack.to_string()
                    })).collect::<Vec<_>>()
                })
            })
            .collect::<Vec<_>>();
        let cards = official_choices(&json!({"sticker_packs":packages}), false).unwrap();
        assert_eq!(cards.len(), 400);
        assert_eq!(cards[399].pack, "Pack 2");
        assert_eq!(cards[399].sticker.id, "2200");
        assert!(cards.iter().all(|choice| !choice.sendable));
    }

    #[test]
    fn ready_projects_at_most_one_budget_of_sticker_metadata_without_member_data() {
        let sticker = |id: usize| {
            json!({"id":id.to_string(), "type":2, "name":"Hi",
            "format_type":1, "available":true, "user":{"email":"not-a-sticker-field"}})
        };
        let data = json!({"guilds":[
            {"id":"19", "unavailable":true, "stickers":[sticker(1)]},
            {"id":"20", "properties":{"stickers":[sticker(2)]}},
            {"id":"21", "stickers":(1..MAX_OBSERVED_GUILD_STICKERS).map(|index| sticker(index + 2)).collect::<Vec<_>>()},
            {"id":"22", "stickers":[sticker(901)]}
        ]});
        let observed = ready_guild_catalogues(&data);
        assert_eq!(
            observed
                .iter()
                .map(|guild| guild.id.as_str())
                .collect::<Vec<_>>(),
            ["20", "21"]
        );
        assert_eq!(
            observed
                .iter()
                .map(|guild| guild.choices.len())
                .sum::<usize>(),
            MAX_OBSERVED_GUILD_STICKERS
        );
        assert!(
            !serde_json::to_string(&observed)
                .unwrap()
                .contains("not-a-sticker-field")
        );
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
