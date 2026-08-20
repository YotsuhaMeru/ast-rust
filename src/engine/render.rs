use super::*;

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
                let size = vec2(texture.width(), texture.height()) * layer.zoom;
                draw_texture_ex(
                    &texture,
                    layer.x,
                    layer.y,
                    Color::new(1.0, 1.0, 1.0, alpha * layer.alpha),
                    DrawTextureParams {
                        dest_size: Some(size),
                        ..Default::default()
                    },
                );
            }
        }
    }

    pub(super) async fn draw_scene(
        &mut self,
        background: Option<String>,
        layers: Vec<Layer>,
        background_layers: Vec<ImageLayer>,
        now: f64,
        alpha: f32,
    ) {
        let tint = Color::new(1.0, 1.0, 1.0, alpha);
        if let Some(key) = background
            && let Some(texture) = self.texture(&key).await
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
        self.draw_background_layers(&background_layers, false, now, alpha)
            .await;
        for layer in layers {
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
        self.draw_background_layers(&background_layers, true, now, alpha)
            .await;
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
            let progress = ((now - effect.started) / IMAGE_TRANSITION_SECONDS).clamp(0.0, 1.0);
            (progress < 1.0).then_some((effect.source, progress as f32))
        });
        if let Some((source, progress)) = transition {
            self.draw_scene(
                source.background,
                source.foregrounds,
                source.background_layers,
                now,
                1.0,
            )
            .await;
            self.draw_scene(
                self.background.clone(),
                self.foregrounds.clone(),
                self.background_layers.clone(),
                now,
                progress,
            )
            .await;
        } else {
            self.transition = None;
            self.draw_scene(
                self.background.clone(),
                self.foregrounds.clone(),
                self.background_layers.clone(),
                now,
                1.0,
            )
            .await;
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
        for (index, choice) in self.choices.iter().enumerate() {
            let rect = Rect::new(
                (STAGE_W - width) * 0.5,
                start_y + index as f32 * 78.0,
                width,
                height,
            );
            let hovered = rect.contains(mouse_stage_position());
            draw_rectangle(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                if hovered {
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
            if hovered && is_mouse_button_pressed(MouseButton::Left) {
                let selected = choice.clone();
                self.choices.clear();
                self.wait = WaitState::None;
                if let Some(file) = selected.target_file {
                    let _ = self.switch_script(&file, None).await;
                } else if let Some(label) = selected.target_label {
                    self.jump_label(&label);
                }
                break;
            }
        }
    }
}
