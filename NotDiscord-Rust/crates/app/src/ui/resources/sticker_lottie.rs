use std::{collections::HashMap, fs::File, io::Read, path::Path};

use rasterlottie::{Animation, RenderConfig, Renderer, Rgba8};
use serde_json::Value;

use super::PictureResult;

pub(super) const MAX_BYTES: u64 = 512 * 1024;
const MAX_CANVAS_SIDE: u32 = 1024;
const MAX_JSON_DEPTH: usize = 40;
const MAX_COMPOSITION_DEPTH: usize = 8;
const MAX_LAYERS_PER_COMPOSITION: usize = 96;
const MAX_DECLARED_LAYERS: usize = 256;
// A value costs one unit. Shapes, layers and full-canvas mask/matte passes
// cost more. Count each use of a precomposition or matte in the expanded limit.
const MAX_DOCUMENT_WORK: usize = 120_000;
const MAX_EXPANDED_WORK: usize = 240_000;
const MAX_FRAME_SAMPLES: usize = 12;
const INVALID: &str = "El sticker Lottie está dañado.";
const TOO_COMPLEX: &str = "El sticker Lottie supera el límite de complejidad.";
const UNSUPPORTED: &str = "El sticker Lottie usa funciones no compatibles.";

pub(super) fn render(path: &Path, side: u32) -> PictureResult {
    let file = File::open(path).map_err(|_| "No se pudo leer el sticker Lottie.")?;
    let metadata = file
        .metadata()
        .map_err(|_| "No se pudo leer el sticker Lottie.")?;
    if !metadata.is_file() || metadata.len() > MAX_BYTES {
        return Err(TOO_COMPLEX.into());
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "No se pudo leer el sticker Lottie.")?;
    render_bytes(&bytes, side)
}

fn render_bytes(bytes: &[u8], side: u32) -> PictureResult {
    if !matches!(side, 64 | 128) || bytes.len() as u64 > MAX_BYTES {
        return Err(TOO_COMPLEX.into());
    }
    let mut document: Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
    // Static previews use the authored vector pose. Mallow also exports
    // rigging controls and post-processing metadata; never run these effects.
    fn strip_effects(composition: &mut Value) {
        if let Some(layers) = composition.get_mut("layers").and_then(Value::as_array_mut) {
            for layer in layers {
                if let Some(layer) = layer.as_object_mut() {
                    layer.remove("ef");
                }
            }
        }
    }
    strip_effects(&mut document);
    if let Some(assets) = document.get_mut("assets").and_then(Value::as_array_mut) {
        for asset in assets {
            strip_effects(asset);
        }
    }
    validate_document(&document)?;
    let animation: Animation = serde_json::from_value(document).map_err(|_| INVALID)?;
    let canvas_side = animation.width.max(animation.height);
    if animation.width == 0
        || animation.height == 0
        || canvas_side > MAX_CANVAS_SIDE
        || !(1.0..=120.0).contains(&animation.frame_rate)
        || !(0.0..=3600.0).contains(&animation.duration_frames())
        || animation.out_point <= animation.in_point
    {
        return Err(TOO_COMPLEX.into());
    }

    let prepared = Renderer::target_corpus()
        .prepare(&animation)
        .map_err(|_| UNSUPPORTED)?;
    // The renderer rounds up. Stepping the scale down by one ULP keeps the
    // longest edge within its requested bucket despite floating-point rounding.
    let scale = (side as f32 / canvas_side as f32).next_down();
    let config = RenderConfig::new(Rgba8::TRANSPARENT, scale);
    let mut pixmap = prepared
        .new_scratch_pixmap_for_config(config)
        .map_err(|_| INVALID)?;
    let first = animation.in_point;
    let last = animation.out_point.next_down();
    let span = last - first;

    // Prefer the first pose, then sample a fixed number of later poses to
    // handle transparent intros. Reuse a single bounded scratch pixmap.
    let mut frames = vec![
        first,
        (first + 1.0).min(last),
        first + span * 0.125,
        first + span * 0.25,
        first + span * 0.5,
        first + span * 0.75,
        first + span * 0.875,
        last,
    ];
    for layer in &animation.layers {
        if frames.len() >= MAX_FRAME_SAMPLES {
            break;
        }
        if !layer.hidden
            && let Some(start) = layer.in_point
            && (first..=last).contains(&start)
            && !frames.contains(&start)
        {
            frames.push(start);
        }
    }
    frames.sort_by(f32::total_cmp);
    frames.dedup();
    for frame in frames {
        prepared
            .render_frame_into_pixmap(frame, config, &mut pixmap)
            .map_err(|_| INVALID)?;
        if pixmap.pixels().iter().any(|pixel| pixel.alpha() != 0) {
            let mut rgba = Vec::with_capacity(pixmap.data().len());
            for pixel in pixmap.pixels() {
                let color = pixel.demultiply();
                rgba.extend_from_slice(&[color.red(), color.green(), color.blue(), color.alpha()]);
            }
            return Ok((pixmap.width(), pixmap.height(), rgba));
        }
    }
    Err("El sticker Lottie no contiene una vista previa visible.".into())
}

fn validate_value(value: &Value, depth: usize, remaining: &mut usize) -> Result<(), &'static str> {
    if depth > MAX_JSON_DEPTH {
        return Err(TOO_COMPLEX);
    }
    charge(remaining, 1)?;
    match value {
        Value::Array(items) => {
            if items.len() > 512 {
                return Err(TOO_COMPLEX);
            }
            for item in items {
                validate_value(item, depth + 1, remaining)?;
            }
        }
        Value::Object(object) => {
            if object.len() > 64 {
                return Err(TOO_COMPLEX);
            }
            // Numeric and split-position x values can occur in ordinary
            // keyframes. A string x can be resolved as a path expression.
            if object.get("x").is_some_and(Value::is_string) {
                return Err(UNSUPPORTED);
            }
            if let Some(kind) = object.get("ty").and_then(Value::as_str) {
                charge(remaining, 32)?;
                match kind {
                    // These operators can grow the work far beyond the
                    // number of declared shapes or vertices.
                    "rp" => return Err(UNSUPPORTED),
                    "st" | "gs"
                        if value["d"]
                            .as_array()
                            .is_some_and(|dashes| !dashes.is_empty()) =>
                    {
                        return Err(UNSUPPORTED);
                    }
                    "sr" => {
                        let points = &value["pt"]["k"];
                        let points = points.as_f64().or_else(|| {
                            let [point] = points.as_array()?.as_slice() else {
                                return None;
                            };
                            point.as_f64()
                        });
                        if !points.is_some_and(|points| (0.0..=32.0).contains(&points)) {
                            return Err(UNSUPPORTED);
                        }
                    }
                    _ => {}
                }
            }
            for (key, item) in object {
                if key.len() > 96 {
                    return Err(TOO_COMPLEX);
                }
                validate_value(item, depth + 1, remaining)?;
            }
        }
        Value::Number(number) if !number.as_f64().is_some_and(|n| n.abs() <= 65_536.0) => {
            return Err(TOO_COMPLEX);
        }
        Value::String(string) if string.len() > 512 => return Err(TOO_COMPLEX),
        _ => {}
    }
    Ok(())
}

fn charge(remaining: &mut usize, work: usize) -> Result<(), &'static str> {
    *remaining = remaining.checked_sub(work).ok_or(TOO_COMPLEX)?;
    Ok(())
}

struct Composition<'a> {
    layers: &'a [Value],
    matte_uses: Vec<usize>,
}

impl<'a> Composition<'a> {
    fn new(document: &'a Value) -> Result<Self, &'static str> {
        let layers = document["layers"].as_array().ok_or(INVALID)?;
        if layers.len() > MAX_LAYERS_PER_COMPOSITION {
            return Err(TOO_COMPLEX);
        }
        let mut indexes = HashMap::new();
        for (position, layer) in layers.iter().enumerate() {
            if !matches!(layer["ty"].as_u64(), Some(0 | 3 | 4))
                || layer["ef"]
                    .as_array()
                    .is_some_and(|effects| !effects.is_empty())
            {
                return Err(UNSUPPORTED);
            }
            if let Some(index) = layer["ind"].as_i64()
                && indexes.insert(index, position).is_some()
            {
                return Err(INVALID);
            }
        }

        let mut matte_uses = vec![0; layers.len()];
        for (position, layer) in layers.iter().enumerate() {
            let mut parent = layer["parent"].as_i64();
            for _ in 0..16 {
                let Some(index) = parent else { break };
                parent = layers[*indexes.get(&index).ok_or(INVALID)?]["parent"].as_i64();
            }
            if parent.is_some() {
                return Err(TOO_COMPLEX);
            }
            if matches!(layer["tt"].as_u64(), Some(1..=4)) {
                let index = layer["tp"]
                    .as_i64()
                    .or_else(|| layer["ind"].as_i64().map(|index| index - 1));
                let source = index
                    .and_then(|index| indexes.get(&index).copied())
                    .or_else(|| position.checked_sub(1))
                    .ok_or(INVALID)?;
                matte_uses[source] += 1;
            }
        }
        Ok(Self { layers, matte_uses })
    }

    fn charge_expansion(
        &self,
        assets: &HashMap<&str, Self>,
        depth: usize,
        copies: usize,
        remaining: &mut usize,
    ) -> Result<(), &'static str> {
        if depth > MAX_COMPOSITION_DEPTH {
            return Err(TOO_COMPLEX);
        }
        for (layer, matte_uses) in self.layers.iter().zip(&self.matte_uses) {
            let masks = layer["masksProperties"].as_array().map_or(0, Vec::len);
            if masks > 8 {
                return Err(TOO_COMPLEX);
            }
            let instances = copies.saturating_mul(1 + matte_uses);
            // Pay for both the vector preparation and possible mask or matte
            // surfaces. Never descend through a composition cycle indefinitely.
            let mut layer_work = MAX_EXPANDED_WORK;
            validate_value(layer, 0, &mut layer_work)?;
            let work = MAX_EXPANDED_WORK - layer_work + 512 + 1_024 * (masks + matte_uses);
            charge(remaining, instances.saturating_mul(work))?;
            if layer["ty"].as_u64() == Some(0) {
                let reference = layer["refId"].as_str().ok_or(INVALID)?;
                assets.get(reference).ok_or(INVALID)?.charge_expansion(
                    assets,
                    depth + 1,
                    instances,
                    remaining,
                )?;
            }
        }
        Ok(())
    }
}

fn validate_document(document: &Value) -> Result<(), &'static str> {
    let mut remaining = MAX_DOCUMENT_WORK;
    validate_value(document, 0, &mut remaining)?;
    let root = Composition::new(document)?;
    let mut assets = HashMap::new();
    if let Some(values) = document.get("assets") {
        let values = values.as_array().ok_or(INVALID)?;
        if values.len() > 32 {
            return Err(TOO_COMPLEX);
        }
        for asset in values {
            // Each accepted asset is a vector precomposition in this document.
            if !asset["p"].is_null() || !asset["u"].is_null() {
                return Err(UNSUPPORTED);
            }
            let id = asset["id"]
                .as_str()
                .filter(|id| !id.is_empty())
                .ok_or(INVALID)?;
            if assets.insert(id, Composition::new(asset)?).is_some() {
                return Err(INVALID);
            }
        }
    }
    let layer_count = root.layers.len()
        + assets
            .values()
            .map(|stack| stack.layers.len())
            .sum::<usize>();
    if layer_count > MAX_DECLARED_LAYERS {
        return Err(TOO_COMPLEX);
    }
    let mut remaining = MAX_EXPANDED_WORK;
    root.charge_expansion(&assets, 0, 1, &mut remaining)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn document(layers: Value) -> Value {
        json!({"v":"5.7.4","fr":30,"ip":0,"op":24,"w":80,"h":40,"layers":layers})
    }

    #[test]
    fn samples_after_a_transparent_intro_and_returns_straight_rgba() {
        let animation = document(json!([{
            "ty":4, "ip":7, "op":24, "ef":[{"mn":"Pseudo/DUIK Ctrl v02"}],
            "shapes":[
                {"ty":"rc", "p":{"a":0,"k":[40,20]}, "s":{"a":0,"k":[40,20]}},
                {"ty":"fl", "c":{"a":0,"k":[1,0.25,0,1]}, "o":{"a":0,"k":50}}
            ]
        }]));
        for side in [64, 128] {
            let (width, height, rgba) =
                render_bytes(&serde_json::to_vec(&animation).unwrap(), side).unwrap();
            assert_eq!((width, height), (side, side / 2));
            assert_eq!(&rgba[..4], &[0, 0, 0, 0]);
            let center = ((height / 2 * width + width / 2) * 4) as usize;
            assert_eq!(rgba[center], 255);
            assert!((62..=66).contains(&rgba[center + 1]));
            assert_eq!(rgba[center + 2], 0);
            assert!((127..=128).contains(&rgba[center + 3]));
        }
    }

    #[test]
    fn rejects_unbounded_precomposition_graphs() {
        let mut animation = document(json!([{"ty":0, "refId":"loop"}]));
        animation["assets"] = json!([{"id":"loop", "layers":[{"ty":0,"refId":"loop"}]}]);
        assert_eq!(validate_document(&animation), Err(TOO_COMPLEX));

        animation["layers"] = json!(vec![json!({"ty":0, "refId":"first"}); 32]);
        animation["assets"] = json!([
            {"id":"first", "layers":vec![json!({"ty":0, "refId":"second"}); 16]},
            {"id":"second", "layers":vec![json!({"ty":4}); 16]}
        ]);
        assert_eq!(validate_document(&animation), Err(TOO_COMPLEX));
    }

    #[test]
    fn rejects_image_assets_expressions_and_repeaters() {
        let mut animation = document(json!([]));
        animation["assets"] = json!([{"id":"image", "p":"https://example.test/image.png"}]);
        assert_eq!(validate_document(&animation), Err(UNSUPPORTED));

        for shape in [
            json!({"ty":"rp"}),
            json!({"ty":"sh","ks":{"x":"expression"}}),
        ] {
            let animation = document(json!([{"ty":4,"shapes":[shape]}]));
            assert_eq!(validate_document(&animation), Err(UNSUPPORTED));
        }
    }

    #[test]
    #[ignore = "offline probe using public Lottie JSON and PNG paths from the environment"]
    fn public_lottie_probe() {
        let source =
            std::env::var_os("NOTDISCORD_LOTTIE_PROBE_INPUT").expect("public Lottie JSON path");
        let output = std::env::var_os("NOTDISCORD_LOTTIE_PROBE_OUTPUT").expect("output PNG path");
        let (width, height, rgba) = render(Path::new(&source), 128).expect("render public sticker");
        image::save_buffer_with_format(
            Path::new(&output),
            &rgba,
            width,
            height,
            image::ColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .expect("save thumbnail");
    }
}
