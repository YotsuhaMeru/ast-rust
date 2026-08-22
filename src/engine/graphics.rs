use super::*;

#[derive(Clone, Copy)]
pub(super) struct Viewport;
pub(super) fn viewport() -> Viewport {
    Viewport
}
pub(super) fn mouse_stage_position() -> Vec2 {
    vec2(
        mouse_position().0 * STAGE_W / screen_width(),
        mouse_position().1 * STAGE_H / screen_height(),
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

pub(super) fn stage_camera() -> Camera2D {
    Camera2D {
        target: vec2(STAGE_W / 2.0, STAGE_H / 2.0),
        zoom: vec2(2.0 / STAGE_W, 2.0 / STAGE_H),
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

pub(super) fn draw_dialogue(
    line: &Dialogue,
    font: Option<&Font>,
    has_portrait: bool,
    visible_characters: usize,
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
    draw_rectangle(
        45.0,
        515.0,
        1190.0,
        170.0,
        Color::new(0.025, 0.035, 0.07, 0.9),
    );
    draw_rectangle_lines(
        45.0,
        515.0,
        1190.0,
        170.0,
        2.0,
        Color::new(0.7, 0.8, 1.0, 0.9),
    );
    let text_left = if has_portrait { 335.0 } else { 82.0 };
    if !line.speaker.is_empty() {
        let speaker_left = if has_portrait { 330.0 } else { 75.0 };
        draw_rectangle(
            speaker_left,
            490.0,
            260.0,
            48.0,
            Color::new(0.08, 0.15, 0.3, 0.96),
        );
        draw_text_center(
            &line.speaker,
            speaker_left + 130.0,
            523.0,
            27.0,
            font,
            WHITE,
        );
    }
    let text_width = 1172.0 - text_left;
    const TEXT_TOP: f32 = 548.0;
    const TEXT_BOTTOM: f32 = 668.0;
    let mut font_size = 28_u16;
    let (visual_lines, line_height) = loop {
        let line_height = f32::from(font_size) * 1.45;
        let max_lines = ((TEXT_BOTTOM - TEXT_TOP) / line_height).floor().max(1.0) as usize;
        let lines = wrap_text(&line.text, &line.font_spans, font, font_size, text_width);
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
    let mut y = TEXT_TOP + f32::from(font_size);
    for visual_line in visual_lines {
        draw_styled_text(
            &visual_line.text,
            visual_line.start,
            &line.font_spans,
            text_left,
            y,
            font,
            font_size,
            WHITE,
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
            let before_width =
                measure_styled_text(before, visual_line.start, &line.font_spans, font, font_size);
            let base_width =
                measure_styled_text(base, ruby.start, &line.font_spans, font, font_size);
            let ruby_size = (font_size / 2).max(9);
            let ruby_width = measure_text(&ruby.reading, font, ruby_size, 1.0).width;
            draw_text_ex(
                &ruby.reading,
                text_left + before_width + (base_width - ruby_width) * 0.5,
                y - f32::from(font_size) * 0.82,
                TextParams {
                    font,
                    font_size: ruby_size,
                    color: WHITE,
                    ..Default::default()
                },
            );
        }
        y += line_height;
    }
    draw_text_ex(
        "▼",
        1180.0,
        660.0,
        TextParams {
            font,
            font_size: 22,
            color: SKYBLUE,
            ..Default::default()
        },
    );
}

pub(super) fn draw_hud(
    font: Option<&Font>,
    auto: bool,
    skip: bool,
    status: &str,
    script: &str,
    preload_remaining: usize,
    preload_total: usize,
) {
    draw_rectangle(0.0, 0.0, STAGE_W, 32.0, Color::new(0.0, 0.0, 0.0, 0.58));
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

pub(super) fn draw_settings(font: Option<&Font>, settings: &Settings, ui: SettingsUi) {
    draw_rectangle(0.0, 0.0, STAGE_W, STAGE_H, Color::new(0.0, 0.0, 0.0, 0.72));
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
) -> f32 {
    text.chars()
        .enumerate()
        .map(|(offset, character)| {
            let size = scaled_font_size(font_size, font_scale_at(spans, start + offset));
            measure_text(character.to_string(), font, size, 1.0).width
        })
        .sum()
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
    color: Color,
) {
    let characters = text.chars().collect::<Vec<_>>();
    let mut offset = 0;
    while offset < characters.len() {
        let scale = font_scale_at(spans, start + offset);
        let run_end = (offset + 1..characters.len())
            .find(|next| font_scale_at(spans, start + *next) != scale)
            .unwrap_or(characters.len());
        let run = characters[offset..run_end].iter().collect::<String>();
        let size = scaled_font_size(font_size, scale);
        draw_text_ex(
            &run,
            x,
            y,
            TextParams {
                font,
                font_size: size,
                color,
                ..Default::default()
            },
        );
        x += measure_text(&run, font, size, 1.0).width;
        offset = run_end;
    }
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
            && measure_styled_text(&candidate, line_start, spans, font, font_size) > max_width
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
