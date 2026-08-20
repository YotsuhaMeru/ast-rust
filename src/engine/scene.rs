use super::*;

pub(super) fn background_layer_from_command(command: &Command) -> Option<ImageLayer> {
    let id = command.integer("id").unwrap_or(0);
    if id <= 0 {
        return None;
    }
    Some(ImageLayer {
        id,
        file: command.string("file")?.to_owned(),
        path: command.string("path").unwrap_or(":bg/").to_owned(),
        x: command.number("x").unwrap_or(0.0) as f32,
        y: command.number("y").unwrap_or(0.0) as f32,
        zoom: command.number("zoom").unwrap_or(100.0) as f32 / 100.0,
        alpha: (command.number("alpha").unwrap_or(255.0) as f32 / 255.0).clamp(0.0, 1.0),
        level: command.number("lv").unwrap_or(0.0) as f32,
        animation_frames: Vec::new(),
        animation_frame_seconds: 0.0,
        animation_started: 0.0,
    })
}

pub(super) fn animation_frame_at(layer: &ImageLayer, now: f64) -> &str {
    if layer.animation_frames.is_empty() || layer.animation_frame_seconds <= 0.0 {
        return &layer.file;
    }
    let elapsed = (now - layer.animation_started).max(0.0);
    let index = (elapsed / layer.animation_frame_seconds) as usize % layer.animation_frames.len();
    &layer.animation_frames[index]
}

pub(super) fn apply_background_layer_to(layers: &mut Vec<ImageLayer>, layer: ImageLayer) {
    if let Some(existing) = layers.iter_mut().find(|existing| existing.id == layer.id) {
        *existing = layer;
    } else {
        layers.push(layer);
        layers.sort_by(|left, right| {
            left.level
                .total_cmp(&right.level)
                .then_with(|| left.id.cmp(&right.id))
        });
    }
}

pub(super) fn foreground_changes_composition(foregrounds: &[Layer], command: &Command) -> bool {
    let mode = command.integer("mode");
    if mode == Some(-2) {
        return !foregrounds.is_empty();
    }
    let id = command.integer("id").unwrap_or(20);
    if mode == Some(-1) {
        return foregrounds.iter().any(|layer| layer.id == id);
    }
    if mode == Some(1) {
        return command.string("ch").is_some_and(|character| {
            foregrounds
                .iter()
                .any(|layer| layer.character.as_deref() == Some(character))
        });
    }
    command.string("file").is_some() && !foregrounds.iter().any(|layer| layer.id == id)
}

pub(super) fn apply_foreground_to(
    foregrounds: &mut Vec<Layer>,
    portrait_candidates: &mut HashMap<String, MessagePortrait>,
    command: &Command,
) {
    let mode = command.integer("mode");
    if mode == Some(-2) {
        foregrounds.clear();
        return;
    }
    let id = command.integer("id").unwrap_or(20);
    if mode == Some(-1) {
        foregrounds.retain(|layer| layer.id != id);
        return;
    }
    let character = command.string("ch").map(str::to_owned);
    let Some(file) = command.string("file") else {
        return;
    };

    if let Some(character) = &character {
        if matches!(mode, Some(1 | 3)) {
            portrait_candidates.insert(
                character.clone(),
                MessagePortrait {
                    character: character.clone(),
                    file: message_portrait_file(file),
                    face: command.string("face").map(str::to_owned),
                    path: message_portrait_path(command.string("path").unwrap_or(":fg/")),
                },
            );
        } else {
            portrait_candidates.remove(character);
        }
        if mode == Some(1) {
            foregrounds.retain(|layer| layer.character.as_ref() != Some(character));
            return;
        }
    } else if mode == Some(1) {
        return;
    }

    let layer = Layer {
        id,
        character,
        file: file.to_owned(),
        face: command.string("face").map(str::to_owned),
        path: command.string("path").unwrap_or(":fg/").to_owned(),
        x: command.number("x").unwrap_or(0.0) as f32,
        y: command.number("y").unwrap_or(0.0) as f32,
    };
    if let Some(existing) = foregrounds.iter_mut().find(|item| item.id == id) {
        *existing = layer;
    } else {
        foregrounds.push(layer);
        foregrounds.sort_by_key(|item| item.id);
    }
}

pub(super) fn message_portrait_path(path: &str) -> String {
    path.replace(":fg", ":fa")
        .replace("/no/", "/fa/")
        .replace("/b1/", "/fa/")
        .replace("/b2/", "/fa/")
        .replace("/c1/", "/fa/")
        .replace("/c2/", "/fa/")
        .replace("/z1/", "/fa/")
        .replace("/z2/", "/fa/")
}

pub(super) fn message_portrait_file(file: &str) -> String {
    for marker in ["_b1", "_b2", "_c1", "_c2", "_z1", "_z2"] {
        if let Some(index) = file.find(marker) {
            let mut converted = file.to_owned();
            converted.replace_range(index..index + marker.len(), "_no");
            return converted;
        }
    }
    file.to_owned()
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct UnsupportedWarning {
    pub(super) key: String,
    pub(super) message: String,
}

pub(super) fn unsupported_warning(command: &Command) -> UnsupportedWarning {
    if command.name == "fgact" {
        let act = command.string("act").unwrap_or("<missing>");
        let character = command.string("ch").unwrap_or("<unknown>");
        let id = command
            .integer("id")
            .map_or_else(|| "<none>".to_owned(), |id| id.to_string());
        UnsupportedWarning {
            key: format!("animation:fgact:{act}"),
            message: format!(
                "unsupported foreground animation command=\"fgact\" act={act:?} ch={character:?} id={id} arguments={:?}",
                command.arguments
            ),
        }
    } else {
        UnsupportedWarning {
            key: format!("command:{}", command.name),
            message: format!(
                "unsupported command={:?} arguments={:?}",
                command.name, command.arguments
            ),
        }
    }
}

pub(super) fn warning_is_new(warnings: &mut HashSet<String>, script: &str, key: &str) -> bool {
    warnings.insert(format!("{script}\0{key}"))
}

pub(super) fn layer_animation_offset(animation: &LayerAnimation, now: f64) -> Vec2 {
    let progress = ((now - animation.started) / animation.duration).clamp(0.0, 1.0) as f32;
    let pulse = (progress * std::f32::consts::PI).sin();
    match animation.action.as_str() {
        "びっくり" | "ジャンプ" => vec2(0.0, -animation.size * pulse),
        "おじぎ" => vec2(0.0, animation.size * pulse),
        "うなづく" => vec2(
            0.0,
            animation.size * (progress * 2.0 * std::f32::consts::PI).sin().abs(),
        ),
        "うんうん" => vec2(
            0.0,
            animation.size * (progress * 4.0 * std::f32::consts::PI).sin().abs(),
        ),
        "いいえ" => vec2(
            animation.size * (progress * 3.0 * std::f32::consts::PI).sin(),
            0.0,
        ),
        "quake" | "縦揺れ" => vec2(
            0.0,
            animation.size * (progress * 10.0 * std::f32::consts::PI).sin() * (1.0 - progress),
        ),
        _ => Vec2::ZERO,
    }
}

pub(super) fn quake_offset(effect: QuakeEffect, now: f64) -> Option<Vec2> {
    let progress = (now - effect.started) / effect.duration;
    if !(0.0..1.0).contains(&progress) {
        return None;
    }
    let decay = (1.0 - progress) as f32;
    let phase = progress as f32 * 20.0 * std::f32::consts::PI;
    Some(vec2(
        phase.sin() * effect.width * decay,
        (phase * 0.87).cos() * effect.height * decay,
    ))
}

pub(super) fn flash_color(effect: FlashEffect, now: f64) -> Option<Color> {
    let total = effect.duration * effect.loops as f64;
    let elapsed = now - effect.started;
    if elapsed < 0.0 || elapsed >= total {
        return None;
    }
    let progress = (elapsed % effect.duration) / effect.duration;
    let alpha = (std::f64::consts::PI * progress).sin() as f32 * effect.alpha;
    Some(Color::new(
        effect.color.r,
        effect.color.g,
        effect.color.b,
        alpha,
    ))
}

pub(super) fn draw_color_tone(tone: &ColorTone) {
    let color = match tone {
        ColorTone::Gray => Color::new(0.3, 0.3, 0.3, 0.34),
        ColorTone::Sepia(color) => Color::new(color.r, color.g * 0.75, color.b * 0.45, 0.30),
        ColorTone::Negative => Color::new(1.0, 1.0, 1.0, 0.38),
        ColorTone::Multiply(color) => Color::new(color.r, color.g, color.b, 0.28),
    };
    draw_rectangle(0.0, 0.0, STAGE_W, STAGE_H, color);
}

pub(super) fn parse_hex_color(value: &str) -> Color {
    let value = value
        .trim()
        .trim_start_matches("0x")
        .trim_start_matches('#');
    let value = value.strip_prefix('x').unwrap_or(value);
    let rgb = u32::from_str_radix(value, 16).unwrap_or(0xffffff);
    Color::from_rgba((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255)
}

pub(super) fn evaluate_flag_expression(flags: &mut HashMap<String, f64>, expression: &str) -> bool {
    let compact: String = expression
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    let Some((target, source)) = compact.split_once('=') else {
        return false;
    };
    if !target.starts_with("f.")
        || !target[2..]
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_')
    {
        return false;
    }
    let value = if let Ok(value) = source.parse::<f64>() {
        value
    } else if let Some((name, delta)) = source.rsplit_once('+') {
        if name != target {
            return false;
        }
        let Ok(delta) = delta.parse::<f64>() else {
            return false;
        };
        flags.get(target).copied().unwrap_or(0.0) + delta
    } else if let Some((name, delta)) = source.rsplit_once('-') {
        if name != target {
            return false;
        }
        let Ok(delta) = delta.parse::<f64>() else {
            return false;
        };
        flags.get(target).copied().unwrap_or(0.0) - delta
    } else {
        return false;
    };
    flags.insert(target.to_owned(), value);
    true
}
