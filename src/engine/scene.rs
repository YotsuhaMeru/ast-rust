use super::*;

fn image_tween_easing(command: &Command) -> ImageTweenEasing {
    match command.string("ease").unwrap_or("out") {
        "none" | "linear" => ImageTweenEasing::Linear,
        "in" | "easein_quad" => ImageTweenEasing::EaseInQuad,
        "inout" | "easeinout_quad" => ImageTweenEasing::EaseInOutQuad,
        _ => ImageTweenEasing::EaseOutQuad,
    }
}

fn image_tween_channel(
    command: &Command,
    start: &str,
    end: &str,
    duration: &str,
    fallback_end: f32,
    scale: f32,
    skipped: bool,
) -> (f32, Option<ImageTweenChannel>) {
    let destination = command
        .number(end)
        .map_or(fallback_end, |value| value as f32 * scale);
    let Some(from) = command.number(start).map(|value| value as f32 * scale) else {
        return (destination, None);
    };
    let milliseconds = command
        .number(duration)
        .or_else(|| command.number("speed"))
        .or_else(|| command.number("time"))
        .unwrap_or(0.0)
        .max(0.0);
    if skipped || milliseconds == 0.0 || command.integer("loop") == Some(-1) {
        return (destination, None);
    }
    (
        destination,
        Some(ImageTweenChannel {
            from,
            to: destination,
            duration: milliseconds / 1000.0,
        }),
    )
}

fn image_layer_from_command(command: &Command, id: i64, skipped: bool) -> Option<ImageLayer> {
    let (x, x_tween) = image_tween_channel(command, "x2", "x", "xsp", 0.0, 1.0, skipped);
    let (y, y_tween) = image_tween_channel(command, "y2", "y", "ysp", 0.0, 1.0, skipped);
    let (zoom, zoom_tween) = image_tween_channel(command, "z2", "zoom", "zsp", 1.0, 0.01, skipped);
    Some(ImageLayer {
        id,
        file: command.string("file")?.to_owned(),
        path: command.string("path").unwrap_or(":bg/").to_owned(),
        x,
        y,
        zoom,
        alpha: (command.number("alpha").unwrap_or(255.0) as f32 / 255.0).clamp(0.0, 1.0),
        base_x: command.number("bx").unwrap_or(0.0) as f32,
        base_y: command.number("by").unwrap_or(0.0) as f32,
        anchor_x: command.number("ax").unwrap_or(640.0) as f32,
        anchor_y: command.number("ay").unwrap_or(360.0) as f32,
        tween: ImageTween {
            x: x_tween,
            y: y_tween,
            zoom: zoom_tween,
            started: None,
            easing: image_tween_easing(command),
        },
        level: command.number("lv").unwrap_or(0.0) as f32,
        animation_frames: Vec::new(),
        animation_frame_seconds: 0.0,
        animation_started: 0.0,
        composite_pieces: Vec::new(),
        video: command.integer("movie") == Some(1),
        video_looped: command.integer("movie") == Some(1) && command.integer("loop") != Some(0),
    })
}

pub(super) fn attach_image_animation(
    layer: &mut ImageLayer,
    command: &Command,
    animation: ImageAnimation,
) {
    // anime_full commands place the descriptor's anchor at bx/by. ImageLayer's
    // renderer stores a top-left base, so translate the descriptor geometry
    // here rather than treating the anchor position as a raw draw position.
    layer.base_x += animation.base_x - animation.anchor_x;
    layer.base_y += animation.base_y - animation.anchor_y;
    if command.number("ax").is_none() {
        layer.anchor_x = animation.anchor_x;
    }
    if command.number("ay").is_none() {
        layer.anchor_y = animation.anchor_y;
    }
    layer.animation_frames = animation.frames;
    layer.animation_frame_seconds = animation.frame_seconds;
}

pub(super) fn attach_image_composite(
    layer: &mut ImageLayer,
    command: &Command,
    composite: ImageComposite,
) {
    if command.number("bx").is_none() {
        layer.base_x = composite.base_x;
    }
    if command.number("by").is_none() {
        layer.base_y = composite.base_y;
    }
    if command.number("ax").is_none() {
        layer.anchor_x = composite.anchor_x;
    }
    if command.number("ay").is_none() {
        layer.anchor_y = composite.anchor_y;
    }
    layer.composite_pieces = composite.pieces;
}

#[cfg(test)]
pub(super) fn background_layer_from_command(command: &Command) -> Option<ImageLayer> {
    let id = command.integer("id").unwrap_or(0);
    (id > 0)
        .then(|| image_layer_from_command(command, id, false))
        .flatten()
}

pub(super) fn background_layer_from_command_with_skip(
    command: &Command,
    skipped: bool,
) -> Option<ImageLayer> {
    let id = command.integer("id").unwrap_or(0);
    (id > 0)
        .then(|| image_layer_from_command(command, id, skipped))
        .flatten()
}

pub(super) fn base_background_layer_from_command(
    command: &Command,
    skipped: bool,
) -> Option<ImageLayer> {
    (command.integer("id").unwrap_or(0) <= 0)
        .then(|| image_layer_from_command(command, 0, skipped))
        .flatten()
}

pub(super) fn activate_image_tweens(layer: &mut ImageLayer, now: f64) {
    if layer.tween.started.is_none()
        && (layer.tween.x.is_some() || layer.tween.y.is_some() || layer.tween.zoom.is_some())
    {
        layer.tween.started = Some(now);
    }
}

fn sample_image_tween_channel(
    channel: Option<ImageTweenChannel>,
    started: Option<f64>,
    easing: ImageTweenEasing,
    now: f64,
    fallback: f32,
) -> f32 {
    let Some(channel) = channel else {
        return fallback;
    };
    let progress = started.map_or(0.0, |started| {
        ((now - started) / channel.duration).clamp(0.0, 1.0) as f32
    });
    let eased = match easing {
        ImageTweenEasing::Linear => progress,
        ImageTweenEasing::EaseInQuad => progress * progress,
        ImageTweenEasing::EaseInOutQuad if progress < 0.5 => 2.0 * progress * progress,
        ImageTweenEasing::EaseInOutQuad => 1.0 - (-2.0 * progress + 2.0).powi(2) / 2.0,
        ImageTweenEasing::EaseOutQuad => 1.0 - (1.0 - progress).powi(2),
    };
    channel.from + (channel.to - channel.from) * eased
}

pub(super) fn image_layer_transform_at(layer: &ImageLayer, now: f64) -> (f32, f32, f32) {
    let easing = layer.tween.easing;
    let started = layer.tween.started;
    (
        sample_image_tween_channel(layer.tween.x, started, easing, now, layer.x),
        sample_image_tween_channel(layer.tween.y, started, easing, now, layer.y),
        sample_image_tween_channel(layer.tween.zoom, started, easing, now, layer.zoom),
    )
}

pub(super) fn video_layer_origin(layer: &ImageLayer, width: f32, height: f32, now: f64) -> Vec2 {
    let (x, y, zoom) = image_layer_transform_at(layer, now);
    vec2(
        layer.base_x + x - width * zoom / 2.0,
        layer.base_y + y - height * zoom / 2.0,
    )
}

fn background_animation_target(layer: &ImageLayer, command: &Command) -> bool {
    if let Some(id) = command.integer("id") {
        return layer.id == id
            && command
                .number("lv")
                .is_none_or(|level| layer.level == level as f32);
    }
    command
        .string("stage")
        .is_none_or(|stage| layer.file.starts_with(stage))
}

pub(super) fn apply_background_movement_to(
    base: &mut Option<ImageLayer>,
    layers: &mut [ImageLayer],
    command: &Command,
    now: f64,
    skipped: bool,
) -> bool {
    let mut target = if command.integer("id").is_some() {
        layers
            .iter_mut()
            .find(|layer| background_animation_target(layer, command))
    } else {
        base.as_mut()
            .filter(|layer| background_animation_target(layer, command))
            .or_else(|| {
                layers
                    .iter_mut()
                    .rev()
                    .find(|layer| background_animation_target(layer, command))
            })
    };
    let Some(layer) = target.as_mut() else {
        return false;
    };

    let (current_x, current_y, current_zoom) = image_layer_transform_at(layer, now);
    let destination_x = current_x + command.number("x").unwrap_or(0.0) as f32;
    let destination_y = current_y + command.number("y").unwrap_or(0.0) as f32;
    let destination_zoom = command
        .number("zoom")
        .map_or(current_zoom, |zoom| zoom as f32 / 100.0);
    let duration = command.number("time").unwrap_or(0.0).max(0.0) / 1000.0;
    let channel = |from, to, supplied| {
        (supplied && !skipped && duration > 0.0).then_some(ImageTweenChannel { from, to, duration })
    };
    layer.x = destination_x;
    layer.y = destination_y;
    layer.zoom = destination_zoom;
    layer.tween = ImageTween {
        x: channel(current_x, destination_x, command.number("x").is_some()),
        y: channel(current_y, destination_y, command.number("y").is_some()),
        zoom: channel(
            current_zoom,
            destination_zoom,
            command.number("zoom").is_some(),
        ),
        started: (!skipped && duration > 0.0).then_some(now),
        easing: image_tween_easing(command),
    };
    true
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
        position_group: command.string("head").unwrap_or_default().to_owned(),
        file: file.to_owned(),
        face: command.string("face").map(str::to_owned),
        path: command.string("path").unwrap_or(":fg/").to_owned(),
        x: command.number("x").unwrap_or(0.0) as f32,
        y: command.number("y").unwrap_or(0.0) as f32,
        zoom: command.number("zoom").unwrap_or(100.0) as f32 / 100.0,
        tween: ImageTween::default(),
    };
    if let Some(existing) = foregrounds.iter_mut().find(|item| item.id == id) {
        *existing = layer;
    } else {
        foregrounds.push(layer);
        foregrounds.sort_by_key(|item| item.id);
    }
}

pub(super) fn foreground_layer_transform_at(layer: &Layer, now: f64) -> (f32, f32, f32) {
    let easing = layer.tween.easing;
    let started = layer.tween.started;
    (
        sample_image_tween_channel(layer.tween.x, started, easing, now, layer.x),
        sample_image_tween_channel(layer.tween.y, started, easing, now, layer.y),
        sample_image_tween_channel(layer.tween.zoom, started, easing, now, layer.zoom),
    )
}

pub(super) fn apply_foreground_movement_to(
    foregrounds: &mut [Layer],
    command: &Command,
    now: f64,
    skipped: bool,
) -> bool {
    let id = command.integer("id").unwrap_or(20);
    let Some(layer) = foregrounds.iter_mut().find(|layer| {
        layer.id == id
            && command
                .string("ch")
                .is_none_or(|character| layer.character.as_deref() == Some(character))
    }) else {
        return false;
    };
    let (current_x, current_y, current_zoom) = foreground_layer_transform_at(layer, now);
    let destination_x = current_x + command.number("x").unwrap_or(0.0) as f32;
    let destination_y = current_y + command.number("y").unwrap_or(0.0) as f32;
    let destination_zoom = command
        .number("zoom")
        .map_or(current_zoom, |zoom| zoom as f32 / 100.0);
    let duration = command.number("time").unwrap_or(0.0).max(0.0) / 1000.0;
    let channel = |from, to, supplied| {
        (supplied && !skipped && duration > 0.0).then_some(ImageTweenChannel { from, to, duration })
    };
    layer.x = destination_x;
    layer.y = destination_y;
    layer.zoom = destination_zoom;
    layer.tween = ImageTween {
        x: channel(current_x, destination_x, command.number("x").is_some()),
        y: channel(current_y, destination_y, command.number("y").is_some()),
        zoom: channel(
            current_zoom,
            destination_zoom,
            command.number("zoom").is_some(),
        ),
        started: (!skipped && duration > 0.0).then_some(now),
        easing: image_tween_easing(command),
    };
    true
}

pub(super) fn framed_foreground_from_command(
    config: &crate::config::GameConfig,
    command: &Command,
    now: f64,
) -> Option<FramedForeground> {
    if command.integer("mode") == Some(-1) {
        return None;
    }
    let frame = command.string("frame").unwrap_or("frame_rt");
    let frame_record = config.foreground_frame(frame);
    let (default_center_x, default_center_y) = frame_record
        .map(|record| {
            (
                record.integer("fx").unwrap_or(config.stage_width / 2) as f32,
                record.integer("fy").unwrap_or(config.stage_height / 2) as f32,
            )
        })
        .or_else(|| legacy_frame_center(frame))?;
    // Artemis allows a framed foreground command to relocate a configured frame.
    // `basex`/`basey` are absolute frame centers, not offsets for the attached fg.
    let center_x = command
        .number("basex")
        .map_or(default_center_x, |x| x as f32);
    let center_y = command
        .number("basey")
        .map_or(default_center_y, |y| y as f32);
    let entry = config.foreground_frame(command.string("disp").unwrap_or("none"));
    Some(FramedForeground {
        frame: frame.to_owned(),
        character: command.string("ch").map(str::to_owned),
        background_file: command.string("bg").unwrap_or("frame_bg").to_owned(),
        background_path: command
            .string("bgpx")
            .unwrap_or_else(|| {
                if command.string("bg").is_some() {
                    ":bg/"
                } else {
                    ":fgf/"
                }
            })
            .to_owned(),
        foreground: None,
        started: now,
        duration: command
            .number("time")
            .unwrap_or(config.foreground_fade_milliseconds as f64)
            .max(1.0)
            / 1000.0,
        entry_x: entry.and_then(|record| record.integer("x")).map_or_else(
            || match command.string("disp").unwrap_or("none") {
                "出左" => 80.0,
                "出右" => -80.0,
                _ => 0.0,
            },
            |value| value as f32,
        ),
        entry_y: entry
            .and_then(|record| record.integer("y"))
            .map_or(0.0, |value| value as f32),
        frame_x: frame_record
            .and_then(|record| record.integer("x"))
            .map_or(0.0, |value| value as f32),
        frame_y: frame_record
            .and_then(|record| record.integer("y"))
            .map_or(0.0, |value| value as f32),
        center_x,
        center_y,
        configured_center_x: default_center_x,
        configured_center_y: default_center_y,
    })
}

pub(super) fn apply_framed_foreground_to(
    config: &crate::config::GameConfig,
    framed: &mut Vec<FramedForeground>,
    foregrounds: &mut Vec<Layer>,
    command: &Command,
    now: f64,
) -> bool {
    let frame = command.string("frame").unwrap_or("frame_rt");
    if command.integer("mode") == Some(-1) {
        let characters = framed
            .iter()
            .filter(|item| item.frame == frame)
            .filter_map(|item| item.character.clone())
            .collect::<HashSet<_>>();
        let changed = framed.iter().any(|item| item.frame == frame);
        framed.retain(|item| item.frame != frame);
        foregrounds.retain(|layer| {
            layer
                .character
                .as_ref()
                .is_none_or(|character| !characters.contains(character))
        });
        return changed;
    }
    let Some(new_frame) = framed_foreground_from_command(config, command, now) else {
        return false;
    };
    if let Some(existing) = framed.iter_mut().find(|item| item.frame == frame) {
        *existing = new_frame;
    } else {
        framed.push(new_frame);
    }
    true
}

pub(super) fn attach_foreground_to_frame(
    framed: &mut [FramedForeground],
    foregrounds: &mut Vec<Layer>,
    character: &str,
    stage_center_x: f32,
) -> bool {
    let Some(frame) = framed
        .iter_mut()
        .find(|frame| frame.character.as_deref() == Some(character))
    else {
        return false;
    };
    let Some(index) = foregrounds
        .iter()
        .position(|layer| layer.character.as_deref() == Some(character))
    else {
        return false;
    };
    let mut layer = foregrounds.remove(index);
    layer.x += frame.configured_center_x - stage_center_x;
    frame.foreground = Some(layer);
    true
}

fn legacy_frame_center(frame: &str) -> Option<(f32, f32)> {
    match frame {
        "frame_ctr" => Some((960.0, 360.0)),
        "frame_rts" => Some((1100.0, 360.0)),
        _ => None,
    }
}

pub(super) fn framed_foreground_offset(frame: &FramedForeground, now: f64) -> Vec2 {
    let progress = ((now - frame.started) / frame.duration).clamp(0.0, 1.0) as f32;
    let base_offset = vec2(
        frame.frame_x + frame.center_x - frame.configured_center_x,
        frame.frame_y + frame.center_y - frame.configured_center_y,
    );
    base_offset + vec2(frame.entry_x, frame.entry_y) * (1.0 - progress)
}

pub(super) fn message_portrait_path(path: &str) -> String {
    path.replace(":fg", ":fa")
        .replace("/no/", "/fa/")
        .replace("/bc/", "/fa/")
        .replace("/b1/", "/fa/")
        .replace("/b2/", "/fa/")
        .replace("/c1/", "/fa/")
        .replace("/c2/", "/fa/")
        .replace("/z1/", "/fa/")
        .replace("/z2/", "/fa/")
}

pub(super) fn message_portrait_file(file: &str) -> String {
    for marker in ["_bc", "_b1", "_b2", "_c1", "_c2", "_z1", "_z2"] {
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
    let progress = layer_animation_progress(animation, now);
    let size = animation.size;
    match animation.action.as_str() {
        "びっくり" | "ジャンプ" => {
            vec2(0.0, sample_keyframes(progress, &[0.0, -size, 0.0]))
        }
        "あくび" => vec2(
            0.0,
            sample_timed_keyframes(
                progress,
                &[
                    (0.0, 0.0),
                    (0.25, -size),
                    (0.75, -(size / 0.66).floor()),
                    (1.0, 0.0),
                ],
            ),
        ),
        "おじぎ" => vec2(
            0.0,
            sample_timed_keyframes(
                progress,
                &[(0.0, 0.0), (0.4, size), (0.7, size * 0.95), (1.0, 0.0)],
            ),
        ),
        "うなづく" => vec2(
            0.0,
            sample_timed_keyframes(
                progress,
                &[(0.0, 0.0), (0.5, size), (0.75, 5.0), (1.0, 0.0)],
            ),
        ),
        "うんうん" => vec2(
            0.0,
            sample_keyframes(progress, &[0.0, size, 0.0, size, 0.0]),
        ),
        "ud" | "浮遊" => vec2(0.0, sample_keyframes(progress, &[0.0, -size, 0.0])),
        "振動下" => vec2(0.0, sample_keyframes(progress, &[0.0, size, 0.0])),
        "振動右" => vec2(sample_keyframes(progress, &[0.0, size, 0.0]), 0.0),
        "振動" => vec2(0.0, sample_keyframes(progress, &[0.0, size, -size, 0.0])),
        "いいえ" | "ゆらゆら" => vec2(
            sample_keyframes(progress, &[0.0, -size, size, -size, 0.0]),
            0.0,
        ),
        "rlr" | "浮遊横" => vec2(
            sample_keyframes(progress, &[0.0, size, -size, size, 0.0]),
            0.0,
        ),
        "縦揺れ" => {
            let reduced = (size * 0.75).ceil();
            vec2(
                0.0,
                sample_keyframes(
                    progress,
                    &[
                        0.0, size, -size, size, -size, reduced, -reduced, reduced, -reduced, 0.0,
                    ],
                ),
            )
        }
        "quake" => vec2(
            0.0,
            size * (progress * 10.0 * std::f32::consts::PI).sin() * (1.0 - progress),
        ),
        _ => Vec2::ZERO,
    }
}

pub(super) fn layer_animation_zoom(animation: &LayerAnimation, now: f64) -> f32 {
    if animation.action != "ドッキリ" {
        return 1.0;
    }
    let progress = layer_animation_progress(animation, now);
    sample_keyframes(progress, &[1.0, animation.size / 100.0, 1.0])
}

fn layer_animation_progress(animation: &LayerAnimation, now: f64) -> f32 {
    let elapsed = (now - animation.started).max(0.0);
    if animation.cycle_duration <= 0.0 {
        return 1.0;
    }
    if elapsed >= animation.duration && animation.duration.is_finite() {
        return 1.0;
    }
    let remainder = elapsed % animation.cycle_duration;
    let epsilon = animation.cycle_duration * f64::EPSILON * 8.0;
    if remainder <= epsilon || animation.cycle_duration - remainder <= epsilon {
        0.0
    } else {
        (remainder / animation.cycle_duration) as f32
    }
}

fn sample_keyframes(progress: f32, values: &[f32]) -> f32 {
    let step = 1.0 / (values.len() - 1) as f32;
    let timed = values
        .iter()
        .enumerate()
        .map(|(index, value)| (index as f32 * step, *value))
        .collect::<Vec<_>>();
    sample_timed_keyframes(progress, &timed)
}

fn sample_timed_keyframes(progress: f32, values: &[(f32, f32)]) -> f32 {
    for window in values.windows(2) {
        let [(start_time, start), (end_time, end)] = window else {
            continue;
        };
        if progress <= *end_time {
            let local = ((progress - start_time) / (end_time - start_time)).clamp(0.0, 1.0);
            return start + (end - start) * local;
        }
    }
    values.last().map_or(0.0, |(_, value)| *value)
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

pub(super) fn draw_color_tone(tone: &ColorTone, stage_width: f32, stage_height: f32) {
    let color = match tone {
        ColorTone::Gray => Color::new(0.3, 0.3, 0.3, 0.34),
        ColorTone::Sepia(color) => Color::new(color.r, color.g * 0.75, color.b * 0.45, 0.30),
        ColorTone::Negative => Color::new(1.0, 1.0, 1.0, 0.38),
        ColorTone::Multiply(color) => Color::new(color.r, color.g, color.b, 0.28),
    };
    draw_rectangle(0.0, 0.0, stage_width, stage_height, color);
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

fn is_flag_name(value: &str) -> bool {
    matches!(value.get(..2), Some("f.") | Some("g.")) && has_flag_identifier(value)
}

fn is_condition_variable(value: &str) -> bool {
    matches!(value.get(..2), Some("f.") | Some("g.") | Some("s.")) && has_flag_identifier(value)
}

fn has_flag_identifier(value: &str) -> bool {
    !value[2..].is_empty()
        && value[2..]
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_')
}

fn flag_value(flags: &HashMap<String, f64>, value: &str) -> Option<f64> {
    value
        .parse::<f64>()
        .ok()
        .or_else(|| is_condition_variable(value).then(|| flags.get(value).copied().unwrap_or(0.0)))
}

pub(super) fn evaluate_flag_condition(flags: &HashMap<String, f64>, expression: &str) -> bool {
    let compact: String = expression
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    compact.split("||").any(|alternative| {
        !alternative.is_empty()
            && alternative.split("&&").all(|comparison| {
                ["==", "!=", ">=", "<=", ">", "<"]
                    .into_iter()
                    .find_map(|operator| {
                        comparison.split_once(operator).map(|(left, right)| {
                            let Some(left) = flag_value(flags, left) else {
                                return false;
                            };
                            let Some(right) = flag_value(flags, right) else {
                                return false;
                            };
                            match operator {
                                "==" => left == right,
                                "!=" => left != right,
                                ">=" => left >= right,
                                "<=" => left <= right,
                                ">" => left > right,
                                "<" => left < right,
                                _ => unreachable!(),
                            }
                        })
                    })
                    .unwrap_or_else(|| {
                        flag_value(flags, comparison).is_some_and(|value| value != 0.0)
                    })
            })
    })
}

pub(super) fn evaluate_flag_expression(flags: &mut HashMap<String, f64>, expression: &str) -> bool {
    let compact: String = expression
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    let Some((target, source)) = compact.split_once('=') else {
        return false;
    };
    if !is_flag_name(target) {
        return false;
    }
    let value = if let Some(value) = flag_value(flags, source) {
        value
    } else if let Some((name, delta)) = source.rsplit_once('+') {
        if name != target {
            return false;
        }
        let Some(delta) = flag_value(flags, delta) else {
            return false;
        };
        flags.get(target).copied().unwrap_or(0.0) + delta
    } else if let Some((name, delta)) = source.rsplit_once('-') {
        if name != target {
            return false;
        }
        let Some(delta) = flag_value(flags, delta) else {
            return false;
        };
        flags.get(target).copied().unwrap_or(0.0) - delta
    } else {
        return false;
    };
    flags.insert(target.to_owned(), value);
    true
}
