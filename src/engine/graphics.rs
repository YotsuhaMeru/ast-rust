use super::*;

#[derive(Clone, Copy)]
pub(super) struct Viewport;
pub(super) fn viewport() -> Viewport {
    Viewport
}
pub(super) fn mouse_stage_position(stage_width: f32, stage_height: f32) -> Vec2 {
    vec2(
        mouse_position().0 * stage_width / screen_width(),
        mouse_position().1 * stage_height / screen_height(),
    )
}

pub(super) fn png_position(bytes: &[u8]) -> Option<Vec2> {
    const SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    if !bytes.starts_with(SIGNATURE) {
        return None;
    }

    let mut offset = SIGNATURE.len();
    while offset.checked_add(12)? <= bytes.len() {
        let length = u32::from_be_bytes(bytes.get(offset..offset + 4)?.try_into().ok()?) as usize;
        let chunk_type = bytes.get(offset + 4..offset + 8)?;
        let data_start = offset + 8;
        let data_end = data_start.checked_add(length)?;
        let next_chunk = data_end.checked_add(4)?;
        let data = bytes.get(data_start..data_end)?;

        if chunk_type == b"tEXt"
            && let Some(separator) = data.iter().position(|byte| *byte == 0)
            && data.get(..separator) == Some(b"comment".as_slice())
            && let Ok(comment) = std::str::from_utf8(&data[separator + 1..])
        {
            let mut fields = comment.split(',');
            if fields.next() == Some("pos") {
                let x = fields.next()?.parse::<f32>().ok()?;
                let y = fields.next()?.parse::<f32>().ok()?;
                return Some(vec2(x, y));
            }
        }

        offset = next_chunk;
        if chunk_type == b"IEND" {
            break;
        }
    }
    None
}

pub(super) fn stage_camera(stage_width: f32, stage_height: f32) -> Camera2D {
    Camera2D {
        target: vec2(stage_width / 2.0, stage_height / 2.0),
        zoom: vec2(2.0 / stage_width, 2.0 / stage_height),
        ..Default::default()
    }
}

pub(super) fn image_base_path(config: &crate::config::GameConfig, tag_path: &str) -> String {
    let logical = tag_path
        .replace('\\', "/")
        .trim_matches('/')
        .trim_start_matches(':')
        .to_owned();
    if logical.starts_with("image/") || logical.starts_with("system/") {
        return logical;
    }
    let (alias, suffix) = logical
        .split_once('/')
        .map_or((logical.as_str(), ""), |(alias, suffix)| (alias, suffix));
    crate::config::join(&config.image_directory(alias), suffix)
}

pub(super) fn image_candidates(
    config: &crate::config::GameConfig,
    file: &str,
    tag_path: &str,
) -> Vec<String> {
    let file = file.replace('\\', "/");
    let file = file.strip_suffix(&config.image_extension).unwrap_or(&file);
    let file = file.trim_start_matches('/').trim_start_matches(':');
    let base = image_base_path(config, tag_path);
    let mut candidates = vec![format!("{base}/{file}{}", config.image_extension)];

    // Some games map :fa to a dedicated face directory. Their scripts retain
    // the conventional trailing /fa/ component even though the physical
    // layout stores each character's portrait files directly below its name.
    // Keep the exact script path first for games that share :fa with :fg.
    let logical_path = tag_path.replace('\\', "/");
    let logical_path = logical_path.trim_matches('/').trim_start_matches(':');
    if let Some(character_path) = logical_path
        .strip_prefix("fa/")
        .and_then(|path| path.strip_suffix("/fa"))
    {
        let fallback_base = crate::config::join(&config.image_directory("fa"), character_path);
        let fallback = format!("{fallback_base}/{file}{}", config.image_extension);
        if !candidates.contains(&fallback) {
            candidates.push(fallback);
        }
    }

    // Older Artemis scripts sometimes repeat the logical directory alias in
    // the filename (for example `path=":cg/", file="cg_exbg01"`) while the
    // archive stores `image/cg/exbg01`. Native image lookup accepts both forms.
    // Keep the literal candidate first so games that really include the prefix
    // remain compatible.
    let alias = logical_path.split('/').next().unwrap_or_default();
    if !file.contains('/')
        && !alias.is_empty()
        && let Some(stripped) = file.strip_prefix(&format!("{alias}_"))
        && !stripped.is_empty()
    {
        let alias_stripped = format!("{base}/{stripped}{}", config.image_extension);
        if !candidates.contains(&alias_stripped) {
            candidates.push(alias_stripped);
        }
    }

    // Some AST commands provide a path relative to the image root (or include
    // a physical asset prefix) even when a tag path is also present.
    let root_candidate = if file.starts_with("image/") || file.starts_with("system/") {
        format!("{file}{}", config.image_extension)
    } else {
        format!(
            "{}{}",
            crate::config::join(&config.image_path, file),
            config.image_extension
        )
    };
    if !candidates.contains(&root_candidate) {
        candidates.push(root_candidate);
    }
    candidates
}

pub(super) fn image_animation_descriptor(
    config: &crate::config::GameConfig,
    file: &str,
    tag_path: &str,
) -> String {
    let file = file.replace('\\', "/");
    let file = file.strip_suffix(".ipt").unwrap_or(&file);
    let file = file.trim_start_matches('/').trim_start_matches(':');
    format!("{}/{file}.ipt", image_base_path(config, tag_path))
}

pub(super) fn parse_image_animation(source: &str) -> Option<ImageAnimation> {
    let table = crate::parser::parse_document(source).ok()?;
    if table.string("mode") != Some("anime_full") {
        return None;
    }
    let base = table.table("base")?;
    let mut frames = table
        .array
        .iter()
        .filter_map(|value| match value {
            crate::parser::Value::String(frame) => Some(frame.clone()),
            crate::parser::Value::Table(frame) => {
                frame.array.first().and_then(|value| match value {
                    crate::parser::Value::String(frame) => Some(frame.clone()),
                    _ => None,
                })
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    if let Some(maximum) = base.integer("max")
        && maximum > 0
    {
        frames.truncate(maximum as usize);
    }
    if frames.is_empty() {
        return None;
    }
    Some(ImageAnimation {
        base_x: base.number("x").unwrap_or(0.0) as f32,
        base_y: base.number("y").unwrap_or(0.0) as f32,
        anchor_x: base.number("ax").unwrap_or(0.0) as f32,
        anchor_y: base.number("ay").unwrap_or(0.0) as f32,
        frames,
        frame_seconds: base.number("time").unwrap_or(100.0).max(1.0) / 1000.0,
    })
}

pub(super) fn parse_image_composite(source: &str) -> Option<ImageComposite> {
    let table = crate::parser::parse_document(source).ok()?;
    if table.string("mode") != Some("cut") {
        return None;
    }
    let base = table.table("base")?;
    let pieces = table
        .array
        .iter()
        .filter_map(|value| match value {
            crate::parser::Value::Table(piece) => Some(ImageCompositePiece {
                file: piece.string("file")?.to_owned(),
                x: piece.number("x").unwrap_or(0.0) as f32,
                y: piece.number("y").unwrap_or(0.0) as f32,
            }),
            _ => None,
        })
        .collect::<Vec<_>>();
    if pieces.is_empty() {
        return None;
    }
    Some(ImageComposite {
        base_x: base.number("x").unwrap_or(0.0) as f32,
        base_y: base.number("y").unwrap_or(0.0) as f32,
        anchor_x: base.number("ax").unwrap_or(640.0) as f32,
        anchor_y: base.number("ay").unwrap_or(360.0) as f32,
        pieces,
    })
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct DialogueSprite {
    pub(super) key: String,
    pub(super) destination: Rect,
    pub(super) source: Rect,
    pub(super) frames: usize,
    pub(super) frame_milliseconds: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct DialogueLayout {
    pub(super) window: Rect,
    pub(super) window_sprite: Option<DialogueSprite>,
    pub(super) body_left: f32,
    pub(super) body_top: f32,
    pub(super) body_width: f32,
    pub(super) body_font_size: u16,
    pub(super) body_ruby_size: u16,
    pub(super) body_baseline_offset: f32,
    pub(super) body_line_height: f32,
    pub(super) body_kerning: f32,
    pub(super) body_color: Color,
    pub(super) body_outline_color: Option<Color>,
    pub(super) body_shadow_color: Option<Color>,
    pub(super) speaker: Rect,
    pub(super) speaker_sprite: Option<DialogueSprite>,
    pub(super) speaker_font_size: u16,
    pub(super) speaker_baseline_offset: f32,
    pub(super) speaker_color: Color,
    pub(super) speaker_outline_color: Option<Color>,
    pub(super) speaker_shadow_color: Option<Color>,
    pub(super) glyph: Rect,
    pub(super) glyph_sprite: Option<DialogueSprite>,
    pub(super) portrait_offset: Vec2,
}

impl DialogueLayout {
    pub(super) fn from_config(config: &crate::config::GameConfig) -> Self {
        let window = config.message_window_entry("bg01");
        let body = config.font("adv01");
        let speaker_window = config.message_window_entry("name");
        // Raspberry calls its name font `name01`, while Hamidashi uses
        // localized `fgname`. Both are native dialogue-name definitions.
        let speaker_font = config.font("name01").or_else(|| config.font("fgname"));
        let glyph = config.message_window_entry("glyph01");
        let portrait = config.message_window_entry("face");

        let window_rect = Rect::new(
            record_number(window, "x", 45.0),
            record_number(window, "y", 515.0),
            record_number(window, "w", 1190.0),
            record_number(window, "h", 170.0),
        );
        let configured_body_font_size = record_u16(body, "size", 28);
        let ruby_size = record_u16(body, "rubysize", 0);
        let configured_speaker_font_size = record_u16(speaker_font, "size", 27);
        let speaker_top_spacing = record_number(speaker_font, "spacetop", 0.0);
        // Like body text, Artemis spacing participates in the font cell rather
        // than scaling the glyph. Hamidashi's fgname uses spacetop=-11, so its
        // 50 px line box contains a 39 px glyph. Raspberry's positive spacing
        // only moves its 36 px glyph downward and must not enlarge it.
        let speaker_font_size = (f32::from(configured_speaker_font_size)
            + speaker_top_spacing.min(0.0))
        .round()
        .max(1.0) as u16;
        let top_spacing = record_number(body, "spacetop", 0.0);
        let middle_spacing = record_number(body, "spacemiddle", 0.0);
        let bottom_spacing = record_number(body, "spacebottom", 0.0);
        // Artemis' `size` describes the body portion of a ruby-aware line box.
        // A negative ruby/body gap overlaps that box and therefore reduces the
        // body raster cell. Passing the unadjusted value to Macroquad treats the
        // complete cell as glyph height, which enlarges text in every title.
        let body_font_size = (f32::from(configured_body_font_size) + middle_spacing.min(0.0))
            .round()
            .max(1.0) as u16;
        // `top` is the top of Artemis' line box. Its baseline includes the
        // configured body size, even when the raster font is reduced to model
        // a negative ruby/body gap. Using the reduced raster size here shifts
        // both supported games upward by exactly `-spacemiddle` pixels.
        let body_baseline_offset = top_spacing
            + f32::from(ruby_size)
            + middle_spacing
            + f32::from(configured_body_font_size);
        let body_line_height = (top_spacing
            + f32::from(ruby_size)
            + middle_spacing
            + f32::from(configured_body_font_size)
            + bottom_spacing)
            .max(1.0);
        Self {
            window: window_rect,
            window_sprite: dialogue_sprite(config, window, window, false),
            body_left: record_number(body, "left", 82.0),
            body_top: record_number(body, "top", 548.0),
            body_width: record_number(body, "width", 1090.0),
            body_font_size,
            body_ruby_size: ruby_size,
            body_baseline_offset,
            body_line_height,
            body_kerning: record_number(body, "kerning", 0.0),
            body_color: record_color(body, "color", WHITE),
            body_outline_color: font_effect_color(body, "outline", "outlinecolor"),
            body_shadow_color: font_effect_color(body, "shadow", "shadowcolor"),
            speaker: Rect::new(
                record_number(
                    speaker_font.or(speaker_window),
                    "left",
                    record_number(speaker_window, "x", 75.0),
                ),
                record_number(
                    speaker_font.or(speaker_window),
                    "top",
                    record_number(speaker_window, "y", 490.0),
                ),
                record_number(
                    speaker_font.or(speaker_window),
                    "width",
                    record_number(speaker_window, "w", 260.0),
                ),
                record_number(speaker_window, "h", 48.0),
            ),
            // Image-name runtimes own this layer dynamically. Their table entry
            // may be a visible dummy image (Aibeya), so it must not be rendered
            // as ordinary message-window chrome.
            speaker_sprite: (!config.message_names_are_images())
                .then(|| dialogue_sprite(config, speaker_window, speaker_window, false))
                .flatten(),
            speaker_font_size,
            speaker_baseline_offset: speaker_top_spacing + f32::from(configured_speaker_font_size),
            speaker_color: record_color(speaker_font, "color", WHITE),
            speaker_outline_color: font_effect_color(speaker_font, "outline", "outlinecolor"),
            speaker_shadow_color: font_effect_color(speaker_font, "shadow", "shadowcolor"),
            glyph: Rect::new(
                record_number(glyph, "x", 1180.0),
                record_number(glyph, "y", 638.0),
                record_number(glyph, "w", 22.0),
                record_number(glyph, "h", 22.0),
            ),
            glyph_sprite: dialogue_sprite(config, glyph, glyph, true),
            portrait_offset: vec2(
                record_number(portrait, "x", 0.0),
                record_number(portrait, "y", 420.0),
            ),
        }
    }
}

fn dialogue_sprite(
    config: &crate::config::GameConfig,
    record: Option<&crate::config::TableRecord>,
    geometry: Option<&crate::config::TableRecord>,
    animated: bool,
) -> Option<DialogueSprite> {
    let record = record?;
    let geometry = geometry?;
    let file = record.string("file")?;
    let width = record_number(Some(geometry), "w", 0.0);
    let height = record_number(Some(geometry), "h", 0.0);
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    // Native `lyc2` treats an all-zero clip as "no clipping". Aibeya uses
    // clip="0,0,0,0" for its 1024×193 message background; forwarding that as
    // a literal zero-area texture source makes the complete window disappear.
    let source = record
        .string("clip")
        .and_then(parse_clip)
        .filter(|clip| clip.w > 0.0 && clip.h > 0.0)
        .unwrap_or(Rect::new(0.0, 0.0, width, height));
    Some(DialogueSprite {
        key: config.ui_asset("ja", file),
        destination: Rect::new(
            record_number(Some(geometry), "x", 0.0),
            record_number(Some(geometry), "y", 0.0),
            width,
            height,
        ),
        source,
        frames: if animated {
            record
                .integer("loop")
                .and_then(|value| usize::try_from(value).ok())
                .unwrap_or_default()
                + 1
        } else {
            1
        },
        frame_milliseconds: record_number(Some(record), "time", 100.0).max(1.0) as f64,
    })
}

fn parse_clip(value: &str) -> Option<Rect> {
    let values = value
        .split(',')
        .map(|part| part.trim().parse::<f32>().ok())
        .collect::<Option<Vec<_>>>()?;
    (values.len() == 4).then(|| Rect::new(values[0], values[1], values[2], values[3]))
}

fn record_number(record: Option<&crate::config::TableRecord>, field: &str, fallback: f32) -> f32 {
    record
        .and_then(|record| record.integer(field))
        .map_or(fallback, |value| value as f32)
}

fn record_u16(record: Option<&crate::config::TableRecord>, field: &str, fallback: u16) -> u16 {
    record
        .and_then(|record| record.integer(field))
        .and_then(|value| u16::try_from(value).ok())
        .filter(|value| *value > 0)
        .unwrap_or(fallback)
}

fn record_color(
    record: Option<&crate::config::TableRecord>,
    field: &str,
    fallback: Color,
) -> Color {
    record
        .and_then(|record| record.string(field))
        .map_or(fallback, super::scene::parse_hex_color)
}

fn font_effect_color(
    record: Option<&crate::config::TableRecord>,
    effect: &str,
    color_field: &str,
) -> Option<Color> {
    let record = record?;
    let enabled_by_flag = record.integer(effect).is_some_and(|value| value != 0);
    let enabled_by_style = record
        .string("style")
        .is_some_and(|styles| styles.split(',').any(|style| style.trim() == effect));
    (enabled_by_flag || enabled_by_style).then(|| record_color(Some(record), color_field, BLACK))
}

pub(super) fn draw_dialogue(
    line: &Dialogue,
    font: Option<&Font>,
    layout: &DialogueLayout,
    visible_characters: usize,
    chrome: (bool, bool, bool, bool),
) {
    let mut visible_line = line.clone();
    visible_line.text = line.text.chars().take(visible_characters).collect();
    visible_line
        .ruby
        .retain(|ruby| ruby.end <= visible_characters);
    visible_line
        .font_spans
        .retain(|span| span.end <= visible_characters);
    let line = &visible_line;
    if !chrome.0 {
        draw_rectangle(
            layout.window.x,
            layout.window.y,
            layout.window.w,
            layout.window.h,
            Color::new(0.025, 0.035, 0.07, 0.9),
        );
        draw_rectangle_lines(
            layout.window.x,
            layout.window.y,
            layout.window.w,
            layout.window.h,
            2.0,
            Color::new(0.7, 0.8, 1.0, 0.9),
        );
    }
    if !line.speaker.is_empty() && !chrome.3 {
        if !chrome.1 {
            draw_rectangle(
                layout.speaker.x,
                layout.speaker.y,
                layout.speaker.w,
                layout.speaker.h,
                Color::new(0.08, 0.15, 0.3, 0.96),
            );
        }
        let dimensions = measure_text(&line.speaker, font, layout.speaker_font_size, 1.0);
        draw_decorated_text(
            &line.speaker,
            layout.speaker.x + (layout.speaker.w - dimensions.width) * 0.5,
            layout.speaker.y + layout.speaker_baseline_offset,
            font,
            layout.speaker_font_size,
            layout.speaker_color,
            layout.speaker_outline_color,
            layout.speaker_shadow_color,
        );
    }
    let text_left = layout.body_left;
    let text_width = layout.body_width;
    let text_top = layout.body_top;
    let text_bottom = layout.window.y + layout.window.h - 17.0;
    let mut font_size = layout.body_font_size;
    let (visual_lines, line_height) = loop {
        let line_height = if font_size == layout.body_font_size {
            layout.body_line_height
        } else {
            f32::from(font_size) * layout.body_line_height / f32::from(layout.body_font_size)
        };
        let max_lines = ((text_bottom - text_top) / line_height).floor().max(1.0) as usize;
        let lines = wrap_text(
            &line.text,
            &line.font_spans,
            font,
            font_size,
            layout.body_kerning,
            text_width,
        );
        if lines.len() <= max_lines || font_size == 16 {
            let mut visible = lines;
            if visible.len() > max_lines {
                visible.truncate(max_lines);
                if let Some(last) = visible.last_mut() {
                    last.text.push('…');
                }
            }
            break (visible, line_height);
        }
        font_size -= 1;
    };
    let baseline_scale = f32::from(font_size) / f32::from(layout.body_font_size);
    let mut y = text_top + layout.body_baseline_offset * baseline_scale;
    for visual_line in visual_lines {
        draw_styled_text(
            &visual_line.text,
            visual_line.start,
            &line.font_spans,
            text_left,
            y,
            font,
            font_size,
            layout.body_kerning,
            layout.body_color,
            layout.body_outline_color,
            layout.body_shadow_color,
        );
        for ruby in line
            .ruby
            .iter()
            .filter(|ruby| ruby.start >= visual_line.start && ruby.end <= visual_line.end)
        {
            let before = character_slice(
                &visual_line.text,
                0,
                ruby.start.saturating_sub(visual_line.start),
            );
            let base = character_slice(
                &visual_line.text,
                ruby.start.saturating_sub(visual_line.start),
                ruby.end.saturating_sub(visual_line.start),
            );
            let before_width = measure_styled_text(
                before,
                visual_line.start,
                &line.font_spans,
                font,
                font_size,
                layout.body_kerning,
            );
            let base_width = measure_styled_text(
                base,
                ruby.start,
                &line.font_spans,
                font,
                font_size,
                layout.body_kerning,
            );
            let ruby_size = if layout.body_ruby_size > 0 {
                scaled_font_size(layout.body_ruby_size, baseline_scale)
            } else {
                (font_size / 2).max(9)
            };
            let ruby_width = measure_text(&ruby.reading, font, ruby_size, 1.0).width;
            draw_decorated_text(
                &ruby.reading,
                text_left + before_width + (base_width - ruby_width) * 0.5,
                y - f32::from(font_size) * 0.82,
                font,
                ruby_size,
                layout.body_color,
                layout.body_outline_color,
                layout.body_shadow_color,
            );
        }
        y += line_height;
    }
    if !chrome.2 {
        draw_text_ex(
            "▼",
            layout.glyph.x,
            layout.glyph.y + layout.glyph.h,
            TextParams {
                font,
                font_size: (layout.glyph.h * 0.6).max(1.0) as u16,
                color: SKYBLUE,
                ..Default::default()
            },
        );
    }
}

pub(super) fn draw_hud(
    font: Option<&Font>,
    auto: bool,
    skip: bool,
    status: &str,
    script: &str,
    preload_progress: (usize, usize),
    stage_width: f32,
) {
    draw_rectangle(0.0, 0.0, stage_width, 32.0, Color::new(0.0, 0.0, 0.0, 0.58));
    let (preload_remaining, preload_total) = preload_progress;
    let preload = if preload_remaining == 0 {
        String::new()
    } else {
        format!(
            " Loading:{}/{}",
            preload_total - preload_remaining,
            preload_total
        )
    };
    let text = format!(
        "{}  [F1]設定 [A]Auto:{} [S]Skip:{} [H]Hide [F5]Save [F9]Load [Esc]End  {}{}",
        script,
        if auto { "ON" } else { "OFF" },
        if skip { "ON" } else { "OFF" },
        status,
        preload
    );
    draw_text_ex(
        &text,
        12.0,
        23.0,
        TextParams {
            font,
            font_size: 19,
            color: LIGHTGRAY,
            ..Default::default()
        },
    );
}

pub(super) fn draw_settings(
    font: Option<&Font>,
    settings: &Settings,
    ui: SettingsUi,
    stage_width: f32,
    stage_height: f32,
) {
    draw_rectangle(
        0.0,
        0.0,
        stage_width,
        stage_height,
        Color::new(0.0, 0.0, 0.0, 0.72),
    );
    draw_rectangle(
        245.0,
        58.0,
        790.0,
        604.0,
        Color::new(0.035, 0.05, 0.09, 0.98),
    );
    draw_rectangle_lines(245.0, 58.0, 790.0, 604.0, 2.0, SKYBLUE);
    draw_text_center("設定", 640.0, 108.0, 34.0, font, WHITE);
    let values = [
        format!("{}%", (settings.bgm_volume * 100.0).round()),
        format!("{}%", (settings.voice_volume * 100.0).round()),
        format!("{}%", (settings.se_volume * 100.0).round()),
        if settings.instant_text {
            "一気に表示".to_owned()
        } else {
            "徐々に表示".to_owned()
        },
        format!("{:.0} 文字/秒", settings.text_characters_per_second),
        format!("{:.2} 秒", settings.auto_no_voice_wait),
        if settings.show_debug_info {
            "表示".to_owned()
        } else {
            "非表示".to_owned()
        },
        "閉じる・保存".to_owned(),
    ];
    let labels = [
        "BGM音量",
        "ボイス音量",
        "SE音量",
        "テキスト表示",
        "表示速度",
        "オート待機（ボイスなし）",
        "デバッグ情報",
        "完了",
    ];
    for (index, (label, value)) in labels.iter().zip(values.iter()).enumerate() {
        let y = 142.0 + index as f32 * 57.0;
        if index == ui.selected {
            draw_rectangle(300.0, y, 680.0, 48.0, Color::new(0.16, 0.30, 0.52, 0.95));
        }
        draw_text_ex(
            label,
            322.0,
            y + 32.0,
            TextParams {
                font,
                font_size: 23,
                color: WHITE,
                ..Default::default()
            },
        );
        draw_text_ex(
            value,
            750.0,
            y + 32.0,
            TextParams {
                font,
                font_size: 23,
                color: SKYBLUE,
                ..Default::default()
            },
        );
    }
    draw_text_ex(
        "↑↓ 項目選択 / ←→ 変更 / Enter 決定 / F1・Esc 保存して閉じる",
        307.0,
        636.0,
        TextParams {
            font,
            font_size: 18,
            color: LIGHTGRAY,
            ..Default::default()
        },
    );
}

pub(super) fn draw_debug_info(font: Option<&Font>, info: DebugInfo<'_>) {
    let lines = [
        format!("FPS: {}", get_fps()),
        format!("Script: {}", info.script),
        format!(
            "Block: {}  Command: {}",
            info.position.block + 1,
            info.position.command + 1
        ),
        format!("Wait: {:?}", info.wait),
        format!("Textures: {}  Sounds: {}", info.textures, info.sounds),
        format!("Layers: {}  Warnings: {}", info.layers, info.warnings),
    ];
    draw_rectangle(12.0, 44.0, 390.0, 158.0, Color::new(0.0, 0.0, 0.0, 0.76));
    for (index, line) in lines.iter().enumerate() {
        draw_text_ex(
            line,
            24.0,
            67.0 + index as f32 * 23.0,
            TextParams {
                font,
                font_size: 17,
                color: LIME,
                ..Default::default()
            },
        );
    }
}

pub(super) fn draw_end(font: Option<&Font>, script: &str) {
    draw_rectangle(
        250.0,
        275.0,
        780.0,
        170.0,
        Color::new(0.02, 0.03, 0.06, 0.95),
    );
    draw_text_center("END / Runtime paused", 640.0, 337.0, 36.0, font, WHITE);
    draw_text_center(script, 640.0, 385.0, 24.0, font, GRAY);
}

pub(super) fn draw_text_center(
    text: &str,
    x: f32,
    y: f32,
    size: f32,
    font: Option<&Font>,
    color: Color,
) {
    let dimensions = measure_text(text, font, size as u16, 1.0);
    draw_text_ex(
        text,
        x - dimensions.width / 2.0,
        y,
        TextParams {
            font,
            font_size: size as u16,
            color,
            ..Default::default()
        },
    );
}

fn font_scale_at(spans: &[crate::ast::FontSpan], character_index: usize) -> f32 {
    spans
        .iter()
        .rev()
        .find(|span| span.start <= character_index && character_index < span.end)
        .map_or(1.0, |span| span.scale)
}

fn scaled_font_size(font_size: u16, scale: f32) -> u16 {
    (f32::from(font_size) * scale).round().clamp(1.0, 255.0) as u16
}

fn measure_styled_text(
    text: &str,
    start: usize,
    spans: &[crate::ast::FontSpan],
    font: Option<&Font>,
    font_size: u16,
    kerning: f32,
) -> f32 {
    let mut characters = text.chars().enumerate().peekable();
    let mut width = 0.0;
    while let Some((offset, character)) = characters.next() {
        let size = scaled_font_size(font_size, font_scale_at(spans, start + offset));
        width += measure_text(character.to_string(), font, size, 1.0).width;
        if characters.peek().is_some() {
            width += kerning;
        }
    }
    width
}

#[allow(clippy::too_many_arguments)]
fn draw_styled_text(
    text: &str,
    start: usize,
    spans: &[crate::ast::FontSpan],
    mut x: f32,
    y: f32,
    font: Option<&Font>,
    font_size: u16,
    kerning: f32,
    color: Color,
    outline_color: Option<Color>,
    shadow_color: Option<Color>,
) {
    let characters = text.chars().collect::<Vec<_>>();
    let mut offset = 0;
    while offset < characters.len() {
        let scale = font_scale_at(spans, start + offset);
        let run_end = (offset + 1..characters.len())
            .find(|next| font_scale_at(spans, start + *next) != scale)
            .unwrap_or(characters.len());
        let size = scaled_font_size(font_size, scale);
        for character in &characters[offset..run_end] {
            let text = character.to_string();
            draw_decorated_text(&text, x, y, font, size, color, outline_color, shadow_color);
            x += measure_text(&text, font, size, 1.0).width + kerning;
        }
        offset = run_end;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_decorated_text(
    text: &str,
    x: f32,
    y: f32,
    font: Option<&Font>,
    font_size: u16,
    color: Color,
    outline_color: Option<Color>,
    shadow_color: Option<Color>,
) {
    let draw = |x, y, color| {
        draw_text_ex(
            text,
            x,
            y,
            TextParams {
                font,
                font_size,
                color,
                ..Default::default()
            },
        );
    };
    if let Some(shadow) = shadow_color {
        draw(x + 2.0, y + 2.0, shadow);
    }
    if let Some(outline) = outline_color {
        for (dx, dy) in [
            (-1.0, -1.0),
            (0.0, -1.0),
            (1.0, -1.0),
            (-1.0, 0.0),
            (1.0, 0.0),
            (-1.0, 1.0),
            (0.0, 1.0),
            (1.0, 1.0),
        ] {
            draw(x + dx, y + dy, outline);
        }
    }
    draw(x, y, color);
}

#[derive(Debug)]
struct VisualLine {
    text: String,
    start: usize,
    end: usize,
}

fn wrap_text(
    text: &str,
    spans: &[crate::ast::FontSpan],
    font: Option<&Font>,
    font_size: u16,
    kerning: f32,
    max_width: f32,
) -> Vec<VisualLine> {
    let mut lines = Vec::new();
    let mut line = String::new();
    let mut line_start = 0;
    let mut character_index = 0;

    for character in text.chars() {
        if character == '\n' {
            lines.push(VisualLine {
                text: std::mem::take(&mut line),
                start: line_start,
                end: character_index,
            });
            character_index += 1;
            line_start = character_index;
            continue;
        }

        let mut candidate = line.clone();
        candidate.push(character);
        if !line.is_empty()
            && measure_styled_text(&candidate, line_start, spans, font, font_size, kerning)
                > max_width
        {
            lines.push(VisualLine {
                text: std::mem::take(&mut line),
                start: line_start,
                end: character_index,
            });
            line_start = character_index;
        }
        line.push(character);
        character_index += 1;
    }

    if !line.is_empty() || lines.is_empty() || text.ends_with('\n') {
        lines.push(VisualLine {
            text: line,
            start: line_start,
            end: character_index,
        });
    }
    lines
}

fn character_slice(text: &str, start: usize, end: usize) -> &str {
    let start_byte = text
        .char_indices()
        .nth(start)
        .map(|(index, _)| index)
        .unwrap_or(text.len());
    let end_byte = text
        .char_indices()
        .nth(end)
        .map(|(index, _)| index)
        .unwrap_or(text.len());
    &text[start_byte..end_byte]
}
