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
    color = color0;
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

const TRANSITION_MASK_FRAGMENT: &str = r#"#version 100
varying mediump vec2 uv;
varying lowp vec4 color;
uniform sampler2D Texture;
uniform sampler2D RuleMask;
uniform mediump float Progress;
uniform mediump float Vague;
void main() {
    lowp vec4 destination = texture2D(Texture, uv) * color;
    mediump float rule = texture2D(RuleMask, uv).r * 255.0;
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
            let file = animation_frame_at(layer, now);
            let Some(key) = self.resolve_image(file, &layer.path) else {
                continue;
            };
            if let Some(texture) = self.texture(&key).await {
                let (x, y, zoom) = image_layer_transform_at(layer, now);
                let size = vec2(texture.width(), texture.height()) * zoom;
                let position = vec2(
                    layer.base_x + x + layer.anchor_x * (1.0 - zoom),
                    layer.base_y + y + layer.anchor_y * (1.0 - zoom),
                );
                draw_texture_ex(
                    &texture,
                    position.x,
                    position.y,
                    Color::new(1.0, 1.0, 1.0, alpha * layer.alpha),
                    DrawTextureParams {
                        dest_size: Some(size),
                        ..Default::default()
                    },
                );
            }
        }
    }

    async fn draw_framed_foregrounds(&mut self, frames: &[FramedForeground], now: f64, alpha: f32) {
        if frames.is_empty() {
            return;
        }
        let target = self
            .frame_render_target
            .get_or_insert_with(|| render_target(STAGE_W as u32, STAGE_H as u32))
            .clone();
        target.texture.set_filter(FilterMode::Linear);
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
            let mut target_camera = stage_camera();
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
                        dest_size: Some(vec2(STAGE_W, STAGE_H)),
                        ..Default::default()
                    },
                );
            }
            if let Some(layer) = &frame.foreground
                && let Some(body_key) = self.resolve_image(&layer.file, &layer.path)
            {
                let body_position = self.image_position(&body_key);
                let position = body_position + vec2(layer.x, layer.y);
                if let Some(texture) = self.texture(&body_key).await {
                    draw_texture(&texture, position.x, position.y, WHITE);
                }
                if let Some(face) = &layer.face
                    && let Some(face_key) = self.resolve_image(face, &layer.path)
                {
                    let face_position = self.image_position(&face_key);
                    let position = position + face_position - body_position;
                    if let Some(texture) = self.texture(&face_key).await {
                        draw_texture(&texture, position.x, position.y, WHITE);
                    }
                }
            }

            set_camera(&stage_camera());
            let Some(mask_key) = self.resolve_image(&frame.frame, ":mask/") else {
                continue;
            };
            let Some(mask) = self.texture(&mask_key).await else {
                continue;
            };
            material.set_texture("FrameMask", mask);
            gl_use_material(&material);
            let x = framed_foreground_offset(frame, now);
            draw_texture_ex(
                &target.texture,
                x,
                0.0,
                Color::new(1.0, 1.0, 1.0, alpha),
                DrawTextureParams {
                    dest_size: Some(vec2(STAGE_W, STAGE_H)),
                    flip_y: true,
                    ..Default::default()
                },
            );
            gl_use_default_material();
            if let Some(frame_key) = self.resolve_image(&frame.frame, ":fgf/")
                && let Some(texture) = self.texture(&frame_key).await
            {
                draw_texture(&texture, x, 0.0, Color::new(1.0, 1.0, 1.0, alpha));
            }
        }
    }

    pub(super) async fn draw_scene(&mut self, scene: &SceneSnapshot, now: f64, alpha: f32) {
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
                    dest_size: Some(vec2(STAGE_W, STAGE_H)),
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
            let body_position = self.image_position(&body_key);
            let animation_offset = self
                .layer_animations
                .iter()
                .find(|animation| animation.id == layer.id)
                .map(|animation| layer_animation_offset(animation, now))
                .unwrap_or(Vec2::ZERO);
            let group_position = body_position + vec2(layer.x, layer.y) + animation_offset;
            if let Some(texture) = self.texture(&body_key).await {
                draw_texture(&texture, group_position.x, group_position.y, tint);
            }
            if let Some(face) = &layer.face
                && let Some(face_key) = self.resolve_image(face, &layer.path)
            {
                let face_position = self.image_position(&face_key);
                let relative_position = face_position - body_position;
                let position = group_position + relative_position;
                if let Some(texture) = self.texture(&face_key).await {
                    draw_texture(&texture, position.x, position.y, tint);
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
        let target = self
            .transition_render_target
            .get_or_insert_with(|| render_target(STAGE_W as u32, STAGE_H as u32))
            .clone();
        target.texture.set_filter(FilterMode::Linear);
        let mut target_camera = stage_camera();
        target_camera.render_target = Some(target.clone());
        set_camera(&target_camera);
        clear_background(Color::new(0.0, 0.0, 0.0, 0.0));
        self.draw_scene(&destination, now, 1.0).await;
        set_camera(&stage_camera());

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
                    vertex: FRAME_MASK_VERTEX,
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
        draw_texture_ex(
            &target.texture,
            0.0,
            0.0,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(STAGE_W, STAGE_H)),
                flip_y: true,
                ..Default::default()
            },
        );
        gl_use_default_material();
    }

    pub(super) async fn draw(&mut self, view: Viewport, font: Option<&Font>) {
        clear_background(BLACK);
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
        let mut camera = stage_camera();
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
        if let Some(tone) = &self.color_tone {
            draw_color_tone(tone);
        }
        if self.message_visible
            && let Some(line) = &self.dialogue
        {
            let has_portrait = self.active_portrait.is_some();
            let visible_characters = self.visible_message_characters();
            draw_dialogue(line, font, has_portrait, visible_characters);
            if let Some(portrait) = self.active_portrait.clone() {
                self.draw_message_portrait(&portrait).await;
            }
        }
        if self.wait == WaitState::Choice {
            self.draw_choices(font).await;
        }
        if self.wait == WaitState::End {
            draw_end(font, &self.script_name);
        }
        if let Some(effect) = self.flash {
            if let Some(color) = flash_color(effect, now) {
                draw_rectangle(0.0, 0.0, STAGE_W, STAGE_H, color);
            } else {
                self.flash = None;
            }
        }
        draw_hud(
            font,
            self.auto,
            self.skip,
            &self.status,
            &self.script_name,
            (self.preload_queue.len() + self.preload_active).min(self.preload_total),
            self.preload_total,
        );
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
            draw_settings(font, &self.settings, ui);
        }
        set_default_camera();
        let _ = view;
    }

    pub(super) async fn draw_message_portrait(&mut self, portrait: &MessagePortrait) {
        const WINDOW_OFFSET: Vec2 = Vec2::new(0.0, 420.0);
        let Some(body_key) = self.resolve_image(&portrait.file, &portrait.path) else {
            return;
        };
        let body_position = self.image_position(&body_key) + WINDOW_OFFSET;
        if let Some(texture) = self.texture(&body_key).await {
            draw_texture(&texture, body_position.x, body_position.y, WHITE);
        }
        if let Some(face) = &portrait.face
            && let Some(face_key) = self.resolve_image(face, &portrait.path)
        {
            let face_position = self.image_position(&face_key) + WINDOW_OFFSET;
            if let Some(texture) = self.texture(&face_key).await {
                draw_texture(&texture, face_position.x, face_position.y, WHITE);
            }
        }
    }

    pub(super) async fn draw_choices(&mut self, font: Option<&Font>) {
        let width = 760.0;
        let height = 64.0;
        let start_y = (STAGE_H - self.choices.len() as f32 * 78.0) * 0.5;
        let mouse = mouse_stage_position();
        let mouse_moved = self.choice_mouse_position != Some(mouse);
        let mouse_clicked = is_mouse_button_pressed(MouseButton::Left);
        if mouse_moved {
            self.focused_choice = None;
            self.choice_mouse_position = Some(mouse);
        }
        for (index, choice) in self.choices.iter().enumerate() {
            let rect = Rect::new(
                (STAGE_W - width) * 0.5,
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
