use super::*;

const FRAME_MASK_VERTEX: &str = r#"#version 100
attribute vec3 position;
attribute vec2 texcoord;
attribute vec4 color0;
varying mediump vec2 uv;
varying lowp vec4 color;
uniform mat4 Model;
uniform mat4 Projection;
void main() {
    gl_Position = Projection * Model * vec4(position, 1.0);
    uv = texcoord;
    color = color0 / 255.0;
}"#;

const FRAME_MASK_FRAGMENT: &str = r#"#version 100
varying mediump vec2 uv;
varying lowp vec4 color;
uniform sampler2D Texture;
uniform sampler2D FrameMask;
void main() {
    lowp vec4 source = texture2D(Texture, uv) * color;
    lowp float mask = texture2D(FrameMask, uv).r;
    gl_FragColor = vec4(source.rgb, source.a * mask);
}"#;

pub(super) const TRANSITION_MASK_VERTEX: &str = r#"#version 100
attribute vec3 position;
attribute vec2 texcoord;
attribute vec4 color0;
varying mediump vec2 uv;
varying mediump vec2 rule_uv;
varying lowp vec4 color;
uniform mat4 Model;
uniform mat4 Projection;
void main() {
    gl_Position = Projection * Model * vec4(position, 1.0);
    uv = texcoord;
    rule_uv = position.xy / vec2(1280.0, 720.0);
    color = color0 / 255.0;
}"#;

pub(super) const TRANSITION_MASK_FRAGMENT: &str = r#"#version 100
varying mediump vec2 uv;
varying mediump vec2 rule_uv;
varying lowp vec4 color;
uniform sampler2D Texture;
uniform sampler2D RuleMask;
uniform mediump float Progress;
uniform mediump float Vague;
void main() {
    lowp vec4 destination = texture2D(Texture, uv) * color;
    mediump float rule = texture2D(RuleMask, rule_uv).r * 255.0;
    mediump float progress = clamp(Progress, 0.0, 1.0);
    mediump float threshold = progress * (255.0 + max(Vague, 0.0));
    mediump float mask = progress <= 0.0 ? 0.0 : (progress >= 1.0 ? 1.0 : (
        Vague <= 0.0
            ? step(rule, threshold)
            : clamp((threshold - rule) / Vague, 0.0, 1.0)
    ));
    gl_FragColor = vec4(destination.rgb, destination.a * mask);
}"#;

impl Engine {
    async fn draw_background_layers(
        &mut self,
        layers: &[ImageLayer],
        foreground: bool,
        now: f64,
        alpha: f32,
    ) {
        for layer in layers
            .iter()
            .filter(|layer| (layer.level >= 5.0) == foreground)
        {
            let (x, y, zoom) = image_layer_transform_at(layer, now);
            let animation_offset = self
                .background_layer_animations
                .iter()
                .find(|animation| animation.id == layer.id)
                .map(|animation| layer_animation_offset(animation, now))
                .unwrap_or(Vec2::ZERO);
            let image_origin = vec2(
                layer.base_x + x + layer.anchor_x * (1.0 - zoom),
                layer.base_y + y + layer.anchor_y * (1.0 - zoom),
            ) + animation_offset;
            let tint = Color::new(1.0, 1.0, 1.0, alpha * layer.alpha);
            if layer.video {
                let Some(playback) = self.layer_videos.get_mut(&layer.id) else {
                    continue;
                };
                let origin = video_layer_origin(
                    layer,
                    playback.texture.width(),
                    playback.texture.height(),
                    now,
                ) + animation_offset;
                while let Ok(frame) = playback.decoder.frames.try_recv() {
                    playback.texture.update(&Image {
                        bytes: frame,
                        width: playback.texture.width() as u16,
                        height: playback.texture.height() as u16,
                    });
                    playback.received_frame = true;
                }
                if playback.received_frame {
                    draw_texture_ex(
                        &playback.texture,
                        origin.x,
                        origin.y,
                        tint,
                        DrawTextureParams {
                            dest_size: Some(
                                vec2(playback.texture.width(), playback.texture.height()) * zoom,
                            ),
                            ..Default::default()
                        },
                    );
                }
                continue;
            }
            let pieces = if layer.composite_pieces.is_empty() {
                vec![ImageCompositePiece {
                    file: animation_frame_at(layer, now).to_owned(),
                    x: 0.0,
                    y: 0.0,
                }]
            } else {
                layer.composite_pieces.clone()
            };
            for piece in pieces {
                let Some(key) = self.resolve_image(&piece.file, &layer.path) else {
                    continue;
                };
                if let Some(texture) = self.texture(&key).await {
                    draw_texture_ex(
                        &texture,
                        image_origin.x + piece.x * zoom,
                        image_origin.y + piece.y * zoom,
                        tint,
                        DrawTextureParams {
                            dest_size: Some(vec2(texture.width(), texture.height()) * zoom),
                            ..Default::default()
                        },
                    );
                }
            }
        }
    }

    async fn draw_framed_foregrounds(&mut self, frames: &[FramedForeground], now: f64, alpha: f32) {
        if frames.is_empty() {
            return;
        }
        let stage = self.stage_size();
        if self.frame_mask_material.is_none() {
            let pipeline_params = PipelineParams {
                color_blend: Some(BlendState::new(
                    Equation::Add,
                    BlendFactor::Value(BlendValue::SourceAlpha),
                    BlendFactor::OneMinusValue(BlendValue::SourceAlpha),
                )),
                ..Default::default()
            };
            self.frame_mask_material = load_material(
                ShaderSource::Glsl {
                    vertex: FRAME_MASK_VERTEX,
                    fragment: FRAME_MASK_FRAGMENT,
                },
                MaterialParams {
                    textures: vec!["FrameMask".to_owned()],
                    pipeline_params,
                    ..Default::default()
                },
            )
            .ok();
        }
        let Some(material) = self.frame_mask_material.clone() else {
            return;
        };

        for frame in frames {
            let Some(mask_key) = self.resolve_image(&frame.frame, ":mask/") else {
                continue;
            };
            let Some(mask) = self.texture(&mask_key).await else {
                continue;
            };
            let frame_size = vec2(mask.width(), mask.height());
            let needs_target = self.frame_render_target.as_ref().is_none_or(|target| {
                target.texture.width() != frame_size.x || target.texture.height() != frame_size.y
            });
            if needs_target {
                self.frame_render_target =
                    Some(render_target(frame_size.x as u32, frame_size.y as u32));
            }
            let target = self.frame_render_target.as_ref().unwrap().clone();
            target.texture.set_filter(FilterMode::Linear);

            let mut target_camera = stage_camera(frame_size.x, frame_size.y);
            target_camera.render_target = Some(target.clone());
            set_camera(&target_camera);
            clear_background(Color::new(0.0, 0.0, 0.0, 0.0));
            if let Some(key) = self.resolve_image(&frame.background_file, &frame.background_path)
                && let Some(texture) = self.texture(&key).await
            {
                draw_texture_ex(
                    &texture,
                    0.0,
                    0.0,
                    WHITE,
                    DrawTextureParams {
                        dest_size: Some(stage),
                        ..Default::default()
                    },
                );
            }
            if let Some(layer) = &frame.foreground
                && let Some(body_key) = self.resolve_image(&layer.file, &layer.path)
            {
                let body_position = self.foreground_image_position(
                    &layer.position_group,
                    &layer.file,
                    &layer.file,
                    &body_key,
                );
                let position = body_position + vec2(layer.x, layer.y);
                if let Some(texture) = self.texture(&body_key).await {
                    draw_texture(&texture, position.x, position.y, WHITE);
                }
                if let Some(face) = &layer.face
                    && let Some(face_key) = self.resolve_image(face, &layer.path)
                {
                    let face_position = self.foreground_image_position(
                        &layer.position_group,
                        &layer.file,
                        face,
                        &face_key,
                    );
                    let position = position + face_position - body_position;
                    if let Some(texture) = self.texture(&face_key).await {
                        draw_texture(&texture, position.x, position.y, WHITE);
                    }
                }
            }

            set_camera(&stage_camera(stage.x, stage.y));
            material.set_texture("FrameMask", mask);
            gl_use_material(&material);
            let offset = framed_foreground_offset(frame, now)
                + self
                    .framed_foreground_animations
                    .get(&frame.frame)
                    .map(|animation| layer_animation_offset(animation, now))
                    .unwrap_or(Vec2::ZERO);
            // `stage_camera` already renders the off-screen scene in Artemis' top-left
            // coordinate system. Flipping it again here inverted only the character and
            // background inside an otherwise upright fgf frame (notably seleob's
            // `float_char`), while the frame border drawn below remained correct.
            draw_texture_ex(
                &target.texture,
                offset.x,
                offset.y,
                Color::new(1.0, 1.0, 1.0, alpha),
                DrawTextureParams {
                    dest_size: Some(frame_size),
                    ..Default::default()
                },
            );
            gl_use_default_material();
            if let Some(frame_key) = self.resolve_image(&frame.frame, ":fgf/")
                && let Some(texture) = self.texture(&frame_key).await
            {
                draw_texture(
                    &texture,
                    offset.x,
                    offset.y,
                    Color::new(1.0, 1.0, 1.0, alpha),
                );
            }
        }
    }

    pub(super) async fn draw_scene(&mut self, scene: &SceneSnapshot, now: f64, alpha: f32) {
        let stage = self.stage_size();
        let tint = Color::new(1.0, 1.0, 1.0, alpha);
        if let Some(layer) = &scene.base_background_layer {
            self.draw_background_layers(std::slice::from_ref(layer), false, now, alpha)
                .await;
        } else if let Some(key) = &scene.background
            && let Some(texture) = self.texture(key).await
        {
            draw_texture_ex(
                &texture,
                0.0,
                0.0,
                tint,
                DrawTextureParams {
                    dest_size: Some(stage),
                    ..Default::default()
                },
            );
        }
        self.draw_background_layers(&scene.background_layers, false, now, alpha)
            .await;
        for layer in &scene.foregrounds {
            let Some(body_key) = self.resolve_image(&layer.file, &layer.path) else {
                continue;
            };
            let body_position = self.foreground_image_position(
                &layer.position_group,
                &layer.file,
                &layer.file,
                &body_key,
            );
            let animation = self
                .layer_animations
                .iter()
                .find(|animation| animation.id == layer.id);
            let animation_offset = animation
                .map(|animation| layer_animation_offset(animation, now))
                .unwrap_or(Vec2::ZERO);
            let animation_zoom = animation
                .map(|animation| layer_animation_zoom(animation, now))
                .unwrap_or(1.0);
            let (x, y, movement_zoom) = foreground_layer_transform_at(layer, now);
            let animation_zoom = animation_zoom * movement_zoom;
            let group_position = body_position + vec2(x, y) + animation_offset;
            let Some(body_texture) = self.texture(&body_key).await else {
                continue;
            };
            // Artemis applies `fgact` to the foreground's containing layer, so body
            // and face must share one pivot. Centering the body gives the native
            // pop effect while keeping independently positioned face parts aligned.
            let pivot = group_position + vec2(body_texture.width(), body_texture.height()) * 0.5;
            let scaled_position = pivot + (group_position - pivot) * animation_zoom;
            draw_texture_ex(
                &body_texture,
                scaled_position.x,
                scaled_position.y,
                tint,
                DrawTextureParams {
                    dest_size: Some(
                        vec2(body_texture.width(), body_texture.height()) * animation_zoom,
                    ),
                    ..Default::default()
                },
            );
            if let Some(face) = &layer.face
                && let Some(face_key) = self.resolve_image(face, &layer.path)
            {
                let face_position = self.foreground_image_position(
                    &layer.position_group,
                    &layer.file,
                    face,
                    &face_key,
                );
                let relative_position = face_position - body_position;
                let position =
                    pivot + (group_position + relative_position - pivot) * animation_zoom;
                if let Some(texture) = self.texture(&face_key).await {
                    draw_texture_ex(
                        &texture,
                        position.x,
                        position.y,
                        tint,
                        DrawTextureParams {
                            dest_size: Some(
                                vec2(texture.width(), texture.height()) * animation_zoom,
                            ),
                            ..Default::default()
                        },
                    );
                }
            }
        }
        self.draw_background_layers(&scene.background_layers, true, now, alpha)
            .await;
        self.draw_framed_foregrounds(&scene.framed_foregrounds, now, alpha)
            .await;
    }

    async fn draw_rule_transition(
        &mut self,
        destination: SceneSnapshot,
        rule_key: &str,
        progress: f32,
        vague: f32,
        now: f64,
    ) {
        if self.transition_mask_material.is_none() {
            let pipeline_params = PipelineParams {
                color_blend: Some(BlendState::new(
                    Equation::Add,
                    BlendFactor::Value(BlendValue::SourceAlpha),
                    BlendFactor::OneMinusValue(BlendValue::SourceAlpha),
                )),
                ..Default::default()
            };
            self.transition_mask_material = load_material(
                ShaderSource::Glsl {
                    vertex: TRANSITION_MASK_VERTEX,
                    fragment: TRANSITION_MASK_FRAGMENT,
                },
                MaterialParams {
                    textures: vec!["RuleMask".to_owned()],
                    uniforms: vec![
                        UniformDesc::new("Progress", UniformType::Float1),
                        UniformDesc::new("Vague", UniformType::Float1),
                    ],
                    pipeline_params,
                },
            )
            .ok();
        }
        let Some(material) = self.transition_mask_material.clone() else {
            return;
        };
        let Some(rule) = self.texture(rule_key).await else {
            return;
        };
        material.set_texture("RuleMask", rule);
        material.set_uniform("Progress", progress);
        material.set_uniform("Vague", vague);
        gl_use_material(&material);
        self.draw_scene(&destination, now, 1.0).await;
        gl_use_default_material();
    }

    async fn draw_message_name_image(&mut self, speaker: &str) -> bool {
        let Some((key, x, y)) = self.assets.config().message_name_image("ja", speaker) else {
            return false;
        };
        if !self.assets.contains(&key) {
            return false;
        }
        let Some(texture) = self.texture(&key).await else {
            return false;
        };
        draw_texture(&texture, x, y, WHITE);
        true
    }

    async fn draw_dialogue_sprite(&mut self, sprite: Option<&DialogueSprite>, now: f64) -> bool {
        let Some(sprite) = sprite else {
            return false;
        };
        let Some(texture) = self.texture(&sprite.key).await else {
            return false;
        };
        let frame = if sprite.frames > 1 {
            ((now * 1000.0 / sprite.frame_milliseconds) as usize) % sprite.frames
        } else {
            0
        };
        let mut source = sprite.source;
        source.x += source.w * frame as f32;
        draw_texture_ex(
            &texture,
            sprite.destination.x,
            sprite.destination.y,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(sprite.destination.w, sprite.destination.h)),
                source: Some(source),
                ..Default::default()
            },
        );
        true
    }

    pub(super) async fn draw(&mut self, view: Viewport, font: Option<&Font>) {
        clear_background(BLACK);
        let stage = self.stage_size();
        let now = get_time();
        let quake_offset = self
            .quake
            .and_then(|effect| quake_offset(effect, now))
            .unwrap_or(Vec2::ZERO);
        if self
            .quake
            .is_some_and(|effect| now - effect.started >= effect.duration)
        {
            self.quake = None;
        }
        let mut camera = stage_camera(stage.x, stage.y);
        camera.target -= quake_offset;
        set_camera(&camera);
        let transition = self.transition.clone().and_then(|effect| {
            let progress =
                runtime::transition_progress(effect.started, effect.duration, now) as f32;
            (progress < 1.0).then_some((effect, progress))
        });
        if let Some((effect, progress)) = transition {
            self.draw_scene(&effect.source, now, 1.0).await;
            let destination = self.scene_snapshot();
            match effect.kind {
                TransitionKind::CrossFade => {
                    self.draw_scene(&destination, now, progress).await;
                }
                TransitionKind::Rule { texture } => {
                    self.draw_rule_transition(destination, &texture, progress, effect.vague, now)
                        .await;
                }
            }
        } else {
            if self
                .transition
                .as_ref()
                .is_some_and(|effect| !effect.blocking)
            {
                self.transition = None;
            }
            let scene = self.scene_snapshot();
            self.draw_scene(&scene, now, 1.0).await;
        }
        self.layer_animations
            .retain(|animation| now - animation.started < animation.duration);
        self.background_layer_animations
            .retain(|animation| now - animation.started < animation.duration);
        if let Some(key) = self
            .brand_logo
            .as_ref()
            .and_then(|state| state.texture.clone())
            && let Some(texture) = self.texture(&key).await
        {
            draw_texture_ex(
                &texture,
                0.0,
                0.0,
                WHITE,
                DrawTextureParams {
                    dest_size: Some(stage),
                    ..Default::default()
                },
            );
        }
        if let Some(tone) = &self.color_tone {
            draw_color_tone(tone, stage.x, stage.y);
        }
        if self.message_visible
            && let Some(line) = self.dialogue.clone()
        {
            let dialogue_layout = DialogueLayout::from_config(self.assets.config());
            let window_drawn = self
                .draw_dialogue_sprite(dialogue_layout.window_sprite.as_ref(), now)
                .await;
            let image_name_mode = self.assets.config().message_names_are_images();
            let speaker_drawn = image_name_mode
                || (!line.speaker.is_empty()
                    && self
                        .draw_dialogue_sprite(dialogue_layout.speaker_sprite.as_ref(), now)
                        .await);
            let name_image_drawn = self.draw_message_name_image(&line.speaker).await;
            // Native image-name modes never fall back to text when an asset is
            // absent; they report/omit the missing image and leave the layer blank.
            let speaker_image_drawn = image_name_mode || name_image_drawn;
            let visible_characters = self.visible_message_characters();
            draw_dialogue(
                &line,
                font,
                &dialogue_layout,
                visible_characters,
                (window_drawn, speaker_drawn, true, speaker_image_drawn),
            );
            // Some Artemis titles retain the stock glyph table entry while omitting
            // the corresponding image (Henpri has no `pc/ja/mw/glyph.png`). Avoid
            // issuing a failing PFS read and use the native-compatible text marker
            // below. Games that ship the configured sprite keep their animation.
            let glyph_sprite = dialogue_layout
                .glyph_sprite
                .as_ref()
                .filter(|sprite| self.assets.contains(&sprite.key));
            let glyph_drawn = self.draw_dialogue_sprite(glyph_sprite, now).await;
            if !glyph_drawn {
                draw_text_ex(
                    "▼",
                    dialogue_layout.glyph.x,
                    dialogue_layout.glyph.y + dialogue_layout.glyph.h,
                    TextParams {
                        font,
                        font_size: (dialogue_layout.glyph.h * 0.6).max(1.0) as u16,
                        color: SKYBLUE,
                        ..Default::default()
                    },
                );
            }
            if self.assets.config().message_portraits_enabled
                && let Some(portrait) = self.active_portrait.clone()
            {
                self.draw_message_portrait(&portrait, dialogue_layout.portrait_offset)
                    .await;
            }
        }
        if self.wait == WaitState::Choice {
            if self.external_map.is_some() {
                self.draw_external_map().await;
            } else {
                self.draw_choices(font).await;
            }
        }
        if self.wait == WaitState::End {
            draw_end(font, &self.script_name);
        }
        if let Some(effect) = self.flash {
            if let Some(color) = flash_color(effect, now) {
                draw_rectangle(0.0, 0.0, stage.x, stage.y, color);
            } else {
                self.flash = None;
            }
        }
        if self.external_map.is_none() {
            draw_hud(
                font,
                self.auto,
                self.skip,
                &self.status,
                &self.script_name,
                (
                    (self.preload_queue.len() + self.preload_active).min(self.preload_total),
                    self.preload_total,
                ),
                stage.x,
            );
        }
        if self.settings.show_debug_info {
            draw_debug_info(
                font,
                DebugInfo {
                    script: &self.script_name,
                    position: self.position,
                    wait: self.wait,
                    textures: self.textures.len(),
                    sounds: self.sounds.len(),
                    layers: self.foregrounds.len(),
                    warnings: self.unsupported_warnings.len(),
                },
            );
        }
        if let Some(ui) = self.settings_ui {
            draw_settings(font, &self.settings, ui, stage.x, stage.y);
        }
        set_default_camera();
        let _ = view;
    }

    pub(super) async fn draw_message_portrait(
        &mut self,
        portrait: &MessagePortrait,
        window_offset: Vec2,
    ) {
        let Some(body_key) = self.resolve_image(&portrait.file, &portrait.path) else {
            return;
        };
        let body_position =
            self.foreground_image_position("", &portrait.file, &portrait.file, &body_key)
                + window_offset;
        if let Some(texture) = self.texture(&body_key).await {
            draw_texture(&texture, body_position.x, body_position.y, WHITE);
        }
        if let Some(face) = &portrait.face
            && let Some(face_key) = self.resolve_image(face, &portrait.path)
        {
            let face_position =
                self.foreground_image_position("", &portrait.file, face, &face_key) + window_offset;
            if let Some(texture) = self.texture(&face_key).await {
                draw_texture(&texture, face_position.x, face_position.y, WHITE);
            }
        }
    }

    pub(super) async fn draw_external_map(&mut self) {
        let Some(map) = self.external_map.clone() else {
            return;
        };
        let Some(background) = self.texture(&map.background).await else {
            return;
        };
        let Some(sprites) = self.texture(&map.sprites).await else {
            return;
        };
        draw_texture(&background, 0.0, 0.0, WHITE);

        let stage = self.stage_size();
        let mouse = mouse_stage_position(stage.x, stage.y);
        let mouse_moved = self.choice_mouse_position != Some(mouse);
        let mouse_clicked = is_mouse_button_pressed(MouseButton::Left);
        if mouse_moved {
            self.focused_choice = None;
            self.choice_mouse_position = Some(mouse);
        }
        let marker_at = |location: usize| {
            map.markers
                .iter()
                .find(|marker| marker.location == location)
                .copied()
        };

        for marker in &map.markers {
            let Some(position) = map.layout.marker_positions.get(marker.location - 1) else {
                continue;
            };
            let Some(source) = map.layout.marker_sources.get(marker.route_index).copied() else {
                continue;
            };
            draw_texture_ex(
                &sprites,
                position.x,
                position.y,
                WHITE,
                DrawTextureParams {
                    source: Some(source),
                    ..Default::default()
                },
            );
        }

        for (index, button) in map.layout.buttons.iter().enumerate() {
            let location = index + 1;
            let marker = marker_at(location);
            let hovered = marker.is_some() && button.rect.contains(mouse);
            if hovered && (mouse_moved || mouse_clicked) {
                self.focused_choice = marker.map(|marker| marker.choice_index);
            }
            let focused =
                marker.is_some_and(|marker| self.focused_choice == Some(marker.choice_index));
            let source = if marker.is_none() {
                button.disabled
            } else if focused {
                button.focused
            } else {
                button.normal
            };
            draw_texture_ex(
                &sprites,
                button.rect.x,
                button.rect.y,
                WHITE,
                DrawTextureParams {
                    source: Some(source),
                    ..Default::default()
                },
            );
        }

        for (index, button) in map.layout.system_buttons.iter().enumerate() {
            let hovered = button.rect.contains(mouse);
            draw_texture_ex(
                &sprites,
                button.rect.x,
                button.rect.y,
                WHITE,
                DrawTextureParams {
                    source: Some(if hovered {
                        button.focused
                    } else {
                        button.normal
                    }),
                    ..Default::default()
                },
            );
            if hovered && mouse_clicked {
                match index {
                    0 => {
                        if let Err(error) = self.save() {
                            self.status = format!("Failed to save: {error}");
                        } else {
                            self.status = "Saved".to_owned();
                        }
                    }
                    1 => {
                        if let Err(error) = self.load_save().await {
                            self.status = format!("Failed to load: {error}");
                        }
                    }
                    2 => {
                        self.settings_ui = Some(SettingsUi { selected: 0 });
                        self.auto = false;
                        self.skip = false;
                    }
                    _ => unreachable!(),
                }
                return;
            }
        }

        if mouse_clicked
            && let Some(choice) = self
                .focused_choice
                .and_then(|index| self.choices.get(index))
                .cloned()
        {
            self.confirm_choice(choice).await;
        }
    }

    pub(super) async fn draw_choices(&mut self, font: Option<&Font>) {
        let stage = self.stage_size();
        let width = 760.0;
        let height = 64.0;
        let start_y = (stage.y - self.choices.len() as f32 * 78.0) * 0.5;
        let mouse = mouse_stage_position(stage.x, stage.y);
        let mouse_moved = self.choice_mouse_position != Some(mouse);
        let mouse_clicked = is_mouse_button_pressed(MouseButton::Left);
        if mouse_moved {
            self.focused_choice = None;
            self.choice_mouse_position = Some(mouse);
        }
        for (index, choice) in self.choices.iter().enumerate() {
            let rect = Rect::new(
                (stage.x - width) * 0.5,
                start_y + index as f32 * 78.0,
                width,
                height,
            );
            let hovered = rect.contains(mouse);
            if hovered && (mouse_moved || mouse_clicked) {
                self.focused_choice = Some(index);
            }
            let focused = self.focused_choice == Some(index);
            draw_rectangle(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                if focused {
                    Color::new(0.25, 0.35, 0.55, 0.96)
                } else {
                    Color::new(0.08, 0.10, 0.16, 0.94)
                },
            );
            draw_rectangle_lines(rect.x, rect.y, rect.w, rect.h, 2.0, WHITE);
            draw_text_center(
                &choice.text,
                rect.x + rect.w / 2.0,
                rect.y + 41.0,
                27.0,
                font,
                WHITE,
            );
            if hovered && mouse_clicked {
                let selected = choice.clone();
                self.confirm_choice(selected).await;
                break;
            }
        }
    }
}

#[cfg(test)]
pub(super) fn external_map_button_source_y(enabled: bool, focused: bool) -> f32 {
    if !enabled {
        176.0
    } else if focused {
        88.0
    } else {
        0.0
    }
}
