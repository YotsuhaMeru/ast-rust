use super::*;

impl Engine {
    pub(super) async fn play_movie(&mut self, file: &str) {
        let Some(key) = resolve_movie_key(&self.assets, file) else {
            self.status = format!("Movie asset not found: {file}");
            return;
        };
        let Ok(path) = self.assets.materialize(&key) else {
            self.status = format!("Failed to prepare movie asset: {file}");
            return;
        };
        self.stop_all_audio();
        self.message_visible = false;

        let Some(mut decoder) = spawn_movie_decoder(&path) else {
            self.status = "FFmpeg was not found; movie playback is unavailable".to_owned();
            eprintln!(
                "[WARN] unable to start FFmpeg for movie {:?}; install FFmpeg or place ffmpeg.exe beside the runtime",
                path.display()
            );
            self.message_visible = true;
            return;
        };
        let mut audio = spawn_movie_audio(&path);
        let texture =
            Texture2D::from_rgba8(STAGE_W as u16, STAGE_H as u16, &vec![0; MOVIE_FRAME_BYTES]);
        texture.set_filter(FilterMode::Linear);
        let mut received_frame = false;

        loop {
            let mut disconnected = false;
            loop {
                match decoder.frames.try_recv() {
                    Ok(frame) => {
                        texture.update(&Image {
                            bytes: frame,
                            width: STAGE_W as u16,
                            height: STAGE_H as u16,
                        });
                        received_frame = true;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        disconnected = true;
                        break;
                    }
                }
            }

            clear_background(BLACK);
            if received_frame {
                set_camera(&stage_camera());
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
                set_default_camera();
            }

            let skip = is_key_pressed(KeyCode::Escape)
                || is_key_pressed(KeyCode::Enter)
                || is_key_pressed(KeyCode::Space)
                || is_mouse_button_pressed(MouseButton::Left);
            if skip || (disconnected && movie_finished(&mut decoder.process)) {
                break;
            }
            next_frame().await;
        }
        let _ = decoder.process.kill();
        let _ = decoder.process.wait();
        if let Some(player) = audio.as_mut() {
            let _ = player.kill();
            let _ = player.wait();
        }
        self.message_visible = true;
        self.status = "Opening movie finished".to_owned();
    }

    pub(super) async fn play_staff_roll(&mut self, character: &str) {
        let Some(spec) = staff_roll_spec(character) else {
            self.status = format!("Unknown staff-roll route: {character}");
            return;
        };
        let base = "image/staff/ja";
        let background_keys = staff_image_parts(&self.assets, base, spec.background, 2);
        let text_keys = staff_image_parts(&self.assets, base, spec.text, 4);
        if background_keys.is_empty() || text_keys.is_empty() {
            self.status = format!("Staff-roll assets not found for {character}");
            return;
        }

        self.stop_all_audio();
        self.message_visible = false;
        self.dialogue = None;
        let duration = staff_roll_duration(&self.assets, spec.bgm)
            .unwrap_or(240.0)
            .max(1.0);
        self.play_bgm(spec.bgm, false, 0.75).await;
        let started = get_time();

        loop {
            let progress = ((get_time() - started) / duration).clamp(0.0, 1.0) as f32;
            clear_background(BLACK);
            set_camera(&stage_camera());
            let background_y = (STAGE_H - spec.background_height) * (1.0 - progress);
            self.draw_staff_parts(&background_keys, background_y).await;
            let text_y = STAGE_H + (STAGE_H - spec.text_height - STAGE_H) * progress;
            self.draw_staff_parts(&text_keys, text_y).await;
            draw_rectangle(0.0, 0.0, STAGE_W, 30.0, Color::new(0.0, 0.0, 0.0, 0.45));
            draw_text_ex(
                "Staff roll  [Enter/Space/Click/Esc] Skip",
                12.0,
                21.0,
                TextParams {
                    font_size: 17,
                    color: LIGHTGRAY,
                    ..Default::default()
                },
            );
            set_default_camera();

            let skip = is_key_pressed(KeyCode::Escape)
                || is_key_pressed(KeyCode::Enter)
                || is_key_pressed(KeyCode::Space)
                || is_mouse_button_pressed(MouseButton::Left);
            if progress >= 1.0 || skip {
                break;
            }
            next_frame().await;
        }
        self.stop_bgm();
        self.message_visible = true;
        self.status = format!("{character} staff roll finished");
    }

    pub(super) async fn draw_staff_parts(&mut self, keys: &[String], origin_y: f32) {
        for (index, key) in keys.iter().enumerate() {
            if let Some(texture) = self.texture(key).await {
                draw_texture(&texture, 0.0, origin_y + index as f32 * 4096.0, WHITE);
            }
        }
    }

    pub(super) async fn play_bgm(&mut self, file: &str, looped: bool, volume: f32) {
        self.stop_bgm();
        let output_volume = volume * self.settings.bgm_volume;

        let single = format!("sound/bgm/{file}.ogg");
        if self.assets.contains(&single) {
            if let Some(key) = self.load_first_sound(std::slice::from_ref(&single)).await
                && let Some(sound) = self.sounds.get(&key)
            {
                play_sound(
                    sound,
                    PlaySoundParams {
                        looped,
                        volume: output_volume,
                    },
                );
                self.bgm = Some(BgmPlayback {
                    active_key: key,
                    continuation: None,
                    continue_at: None,
                    loop_continuation: false,
                    volume,
                });
            }
            return;
        }

        let intro = format!("sound/bgm/{file}_a.ogg");
        let continuation = format!("sound/bgm/{file}_b.ogg");
        let Some(intro_key) = self.load_first_sound(std::slice::from_ref(&intro)).await else {
            return;
        };
        let continuation_key = self
            .load_first_sound(std::slice::from_ref(&continuation))
            .await;
        let duration = self
            .assets
            .read(&intro)
            .ok()
            .and_then(|bytes| ogg_duration(&bytes));
        if let Some(sound) = self.sounds.get(&intro_key) {
            play_sound(
                sound,
                PlaySoundParams {
                    looped: false,
                    volume: output_volume,
                },
            );
            self.bgm = Some(BgmPlayback {
                active_key: intro_key,
                continuation: continuation_key,
                continue_at: duration.map(|seconds| get_time() + seconds),
                loop_continuation: looped,
                volume,
            });
        }
    }

    pub(super) fn update_bgm(&mut self) {
        let Some(playback) = &self.bgm else {
            return;
        };
        let Some(continue_at) = playback.continue_at else {
            return;
        };
        if get_time() < continue_at {
            return;
        }

        let active_key = playback.active_key.clone();
        let continuation = playback.continuation.clone();
        let looped = playback.loop_continuation;
        let volume = playback.volume;
        if let Some(sound) = self.sounds.get(&active_key) {
            stop_sound(sound);
        }
        if let Some(key) = continuation
            && let Some(sound) = self.sounds.get(&key)
        {
            play_sound(
                sound,
                PlaySoundParams {
                    looped,
                    volume: volume * self.settings.bgm_volume,
                },
            );
            self.bgm = Some(BgmPlayback {
                active_key: key,
                continuation: None,
                continue_at: None,
                loop_continuation: false,
                volume,
            });
        } else {
            self.bgm = None;
        }
    }

    pub(super) async fn play_voice(&mut self, file: &str, character: Option<&str>) {
        self.stop_voice();
        let mut candidates = Vec::new();
        if let Some(character) = character {
            candidates.push(format!("sound/vo/{character}/{file}.ogg"));
        }
        candidates.push(format!("sound/vo/{file}.ogg"));
        if let Some(key) = self.load_first_sound(&candidates).await {
            let duration = self
                .assets
                .read(&key)
                .ok()
                .and_then(|bytes| ogg_duration(&bytes));
            if let Some(sound) = self.sounds.get(&key) {
                play_sound(
                    sound,
                    PlaySoundParams {
                        looped: false,
                        volume: 0.85 * self.settings.voice_volume,
                    },
                );
                self.voice = Some(key);
                self.voice_ends_at = duration.map(|seconds| get_time() + seconds);
            }
        }
    }

    pub(super) async fn play_loop_voice(
        &mut self,
        file: &str,
        character: Option<&str>,
        looped: bool,
        volume: f32,
    ) {
        self.stop_loop_voice(character);
        let mut candidates = vec![format!("sound/bgv/{file}.ogg")];
        if let Some(character) = character {
            candidates.push(format!("sound/vo/{character}/{file}.ogg"));
        }
        candidates.push(format!("sound/vo/{file}.ogg"));
        if let Some(key) = self.load_first_sound(&candidates).await
            && let Some(sound) = self.sounds.get(&key)
        {
            play_sound(
                sound,
                PlaySoundParams {
                    looped,
                    volume: volume * self.settings.voice_volume,
                },
            );
            self.loop_voices
                .insert(character.unwrap_or_default().to_owned(), key);
        }
    }

    pub(super) async fn play_effect(&mut self, id: i64, file: &str, looped: bool, volume: f32) {
        self.stop_effect(id);
        let candidates = [
            format!("sound/se/{file}.ogg"),
            format!("sound/bgv/{file}.ogg"),
        ];
        if let Some(key) = self.load_first_sound(&candidates).await
            && let Some(sound) = self.sounds.get(&key)
        {
            play_sound(
                sound,
                PlaySoundParams {
                    looped,
                    volume: volume * self.settings.se_volume,
                },
            );
            self.effects.insert(id, key);
        }
    }

    pub(super) async fn insert_prepared_sound(&mut self, key: String, bytes: &[u8]) {
        if self.sounds.contains_key(&key) {
            return;
        }
        if let Ok(sound) = load_sound_from_bytes(bytes).await {
            self.sounds.insert(key, sound);
        }
    }

    pub(super) async fn load_first_sound(&mut self, candidates: &[String]) -> Option<String> {
        for candidate in candidates {
            if !self.assets.contains(candidate) {
                continue;
            }
            if !self.sounds.contains_key(candidate)
                && let Ok(bytes) = self.assets.read(candidate)
            {
                // quad-snd resamples non-44.1 kHz audio with nearest-neighbour
                // interpolation. These assets are 48 kHz, so prepare a 44.1 kHz
                // WAV ourselves to avoid audible quantisation/aliasing distortion.
                let prepared = prepare_sound_for_quad_snd(&bytes).unwrap_or(bytes);
                if let Ok(sound) = load_sound_from_bytes(&prepared).await {
                    self.sounds.insert(candidate.clone(), sound);
                }
            }
            if self.sounds.contains_key(candidate) {
                return Some(candidate.clone());
            }
        }
        None
    }

    pub(super) fn stop_bgm(&mut self) {
        if let Some(playback) = self.bgm.take()
            && let Some(sound) = self.sounds.get(&playback.active_key)
        {
            stop_sound(sound);
        }
    }

    pub(super) fn stop_voice(&mut self) {
        if let Some(key) = self.voice.take()
            && let Some(sound) = self.sounds.get(&key)
        {
            stop_sound(sound);
        }
        self.voice_ends_at = None;
    }

    pub(super) fn stop_loop_voice(&mut self, character: Option<&str>) {
        let keys = if let Some(character) = character {
            self.loop_voices
                .remove(character)
                .into_iter()
                .collect::<Vec<_>>()
        } else {
            self.loop_voices.drain().map(|(_, key)| key).collect()
        };
        for key in keys {
            if let Some(sound) = self.sounds.get(&key) {
                stop_sound(sound);
            }
        }
    }

    pub(super) fn stop_effect(&mut self, id: i64) {
        if let Some(key) = self.effects.remove(&id)
            && let Some(sound) = self.sounds.get(&key)
        {
            stop_sound(sound);
        }
    }

    pub(super) fn stop_all_effects(&mut self) {
        let keys = self.effects.drain().map(|(_, key)| key).collect::<Vec<_>>();
        for key in keys {
            if let Some(sound) = self.sounds.get(&key) {
                stop_sound(sound);
            }
        }
    }

    pub(super) fn stop_all_audio(&mut self) {
        self.stop_voice();
        self.stop_loop_voice(None);
        self.stop_all_effects();
        self.stop_bgm();
    }
}
