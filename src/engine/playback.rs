use super::*;

impl Engine {
    pub(super) async fn play_movie(&mut self, file: &str) -> bool {
        self.play_movie_with_extension(file, None, false).await
    }

    pub(super) async fn play_movie_with_extension(
        &mut self,
        file: &str,
        preferred_extension: Option<&str>,
        preserve_voice: bool,
    ) -> bool {
        let Some(path) = resolve_movie_path_with_extension(&self.assets, file, preferred_extension)
        else {
            self.status = format!("Movie asset not found: {file}");
            eprintln!(
                "[load error] movie asset was not found: game={:?}, file={file:?}, preferred_extension={preferred_extension:?}",
                self.assets.config().game_title
            );
            return false;
        };
        if preserve_voice {
            self.stop_bgm();
            self.stop_all_effects_faded(0.0);
            self.stop_loop_voice_faded(None, 0.0);
        } else {
            self.stop_all_audio();
        }
        self.message_visible = false;

        let stage = self.stage_size();
        let (movie_width, movie_height) = self.movie_dimensions();
        let Some(mut decoder) = spawn_movie_decoder(&path, movie_width, movie_height) else {
            self.status = "FFmpeg was not found; movie playback is unavailable".to_owned();
            eprintln!(
                "[load error] game={:?} unable to start FFmpeg for movie {:?}; install FFmpeg or place ffmpeg.exe beside the runtime",
                self.assets.config().game_title,
                path.display()
            );
            self.message_visible = true;
            return false;
        };
        let mut audio = spawn_movie_audio(&path);
        let frame_bytes = movie_width as usize * movie_height as usize * 4;
        let texture = Texture2D::from_rgba8(
            movie_width as u16,
            movie_height as u16,
            &vec![0; frame_bytes],
        );
        texture.set_filter(FilterMode::Linear);
        let mut received_frame = false;
        let input_skipped = loop {
            let mut disconnected = false;
            loop {
                match decoder.frames.try_recv() {
                    Ok(frame) => {
                        texture.update(&Image {
                            bytes: frame,
                            width: movie_width as u16,
                            height: movie_height as u16,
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
                set_camera(&stage_camera(stage.x, stage.y));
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
                set_default_camera();
            }

            let skip = is_key_pressed(KeyCode::Escape)
                || is_key_pressed(KeyCode::Enter)
                || is_key_pressed(KeyCode::Space)
                || is_mouse_button_pressed(MouseButton::Left);
            if skip {
                break true;
            }
            if disconnected && movie_finished(&mut decoder.process) {
                break false;
            }
            next_frame().await;
        };
        let _ = decoder.process.kill();
        let _ = decoder.process.wait();
        if let Some(player) = audio.as_mut() {
            let _ = player.kill();
            let _ = player.wait();
        }
        self.message_visible = true;
        self.status = "Opening movie finished".to_owned();
        input_skipped
    }

    pub(super) async fn play_staff_roll(&mut self, character: &str) {
        let Some(spec) = self.assets.config().staff_roll_spec(character) else {
            self.status = format!("Unknown staff-roll route: {character}");
            return;
        };
        let background_name = spec.background.clone();
        let text_name = spec.text.clone();
        let bgm = spec.bgm.clone();
        let base = staff_image_base(self.assets.config(), "ja");
        let Some(background) = staff_image_composite(&self.assets, &base, &background_name) else {
            self.status =
                format!("Staff-roll background metadata or assets not found for {character}");
            return;
        };
        let Some(text) = staff_image_composite(&self.assets, &base, &text_name) else {
            self.status = format!("Staff-roll text metadata or assets not found for {character}");
            return;
        };

        self.stop_all_audio();
        self.message_visible = false;
        self.dialogue = None;
        let duration = staff_roll_duration(&self.assets, &bgm)
            .unwrap_or(240.0)
            .max(1.0);
        self.play_bgm(&bgm, false, 0.75, 0.0, None).await;
        let started = get_time();
        let stage = self.stage_size();

        loop {
            let progress = ((get_time() - started) / duration).clamp(0.0, 1.0) as f32;
            clear_background(BLACK);
            set_camera(&stage_camera(stage.x, stage.y));
            let background_y = (stage.y - background.height) * (1.0 - progress);
            self.draw_staff_parts(&background.parts, background_y).await;
            let text_y = stage.y - text.height * progress;
            self.draw_staff_parts(&text.parts, text_y).await;
            draw_rectangle(0.0, 0.0, stage.x, 30.0, Color::new(0.0, 0.0, 0.0, 0.45));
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

    pub(super) async fn draw_staff_parts(&mut self, parts: &[StaffImagePart], origin_y: f32) {
        for part in parts {
            if let Some(texture) = self.texture(&part.key).await {
                draw_texture(&texture, part.x, origin_y + part.y, WHITE);
            }
        }
    }

    pub(super) async fn play_bgm(
        &mut self,
        file: &str,
        looped: bool,
        gain: f32,
        fade_milliseconds: f64,
        pan: Option<f32>,
    ) {
        let file = self.assets.config().bgm_file(file).to_owned();
        let file = file.as_str();
        let now = get_time();
        let gain = gain.clamp(0.0, 1.0);

        // Artemis compares the resolved logical file and updates an existing stream
        // in place. In particular this must not seek the sound back to its start.
        if let Some(playback) = self.bgm.as_mut()
            && playback.logical_track == file
        {
            playback.update_same_track(gain, pan, fade_milliseconds, now);
            return;
        }

        let single = self.assets.config().sound_asset("bgm", file);
        let (active_key, continuation, continue_at, active_looped) =
            if self.assets.contains(&single) {
                let Some(key) = self.load_first_sound(std::slice::from_ref(&single)).await else {
                    return;
                };
                (key, None, None, looped)
            } else {
                let intro = self
                    .assets
                    .config()
                    .sound_asset("bgm", &format!("{file}_a"));
                let continuation_path = self
                    .assets
                    .config()
                    .sound_asset("bgm", &format!("{file}_b"));
                let Some(key) = self.load_first_sound(std::slice::from_ref(&intro)).await else {
                    return;
                };
                let continuation = self
                    .load_first_sound(std::slice::from_ref(&continuation_path))
                    .await;
                let continue_at = self
                    .assets
                    .read(&intro)
                    .ok()
                    .and_then(|bytes| ogg_continuation_delay(&bytes))
                    .map(|seconds| now + seconds);
                (key, continuation, continue_at, false)
            };

        let fade_seconds = fade_milliseconds.max(0.0) / 1000.0;
        let initial_gain = if fade_seconds > 0.0 { 0.0 } else { gain };
        let mut playback = BgmPlayback {
            logical_track: file.to_owned(),
            active_key,
            continuation,
            continue_at,
            loop_continuation: looped,
            gain: initial_gain,
            pan: pan.unwrap_or(0.0).clamp(-1.0, 1.0),
            tween: None,
        };
        if fade_seconds > 0.0 {
            playback.tween_gain(gain, fade_milliseconds, now, false);
        }
        let Some(sound) = self.sounds.get(&playback.active_key) else {
            return;
        };
        play_sound(
            sound,
            PlaySoundParams {
                looped: active_looped,
                volume: initial_gain * self.settings.bgm_volume,
            },
        );

        if let Some(mut old) = self.bgm.take() {
            if fade_seconds > 0.0 {
                old.tween_gain(0.0, fade_milliseconds, now, true);
                self.fading_bgms.push(old);
            } else if let Some(sound) = self.sounds.get(&old.active_key) {
                stop_sound(sound);
            }
        }
        self.bgm = Some(playback);
    }

    pub(super) fn fade_bgm(&mut self, gain: f32, milliseconds: f64) {
        if let Some(playback) = self.bgm.as_mut() {
            playback.tween_gain(gain, milliseconds, get_time(), false);
        }
    }

    pub(super) fn stop_bgm_faded(&mut self, milliseconds: f64) {
        let now = get_time();
        if milliseconds <= 0.0 {
            self.stop_bgm();
            return;
        }
        if let Some(mut playback) = self.bgm.take() {
            playback.tween_gain(0.0, milliseconds, now, true);
            self.fading_bgms.push(playback);
        }
        for playback in &mut self.fading_bgms {
            playback.tween_gain(0.0, milliseconds, now, true);
        }
    }

    pub(super) fn update_bgm(&mut self) {
        let now = get_time();
        if let Some(playback) = self.bgm.as_mut()
            && update_bgm_playback(playback, &self.sounds, self.settings.bgm_volume, now)
        {
            self.bgm = None;
        }
        self.fading_bgms.retain_mut(|playback| {
            !update_bgm_playback(playback, &self.sounds, self.settings.bgm_volume, now)
        });
    }

    pub(super) async fn play_system_voice(&mut self, group: &str) -> bool {
        let candidates = self
            .assets
            .config()
            .system_voice_assets(group)
            .into_iter()
            .filter(|key| self.assets.contains(key))
            .collect::<Vec<_>>();
        if candidates.is_empty() {
            self.status = format!("System-voice group not found: {group}");
            return false;
        }
        let index = macroquad::rand::gen_range(0, candidates.len() as i32) as usize;
        let key = candidates[index].clone();

        self.stop_voice_faded(0.0);
        if self
            .load_first_sound(std::slice::from_ref(&key))
            .await
            .is_none()
        {
            return false;
        }
        let duration = self
            .assets
            .read(&key)
            .ok()
            .and_then(|bytes| ogg_duration(&bytes));
        let now = get_time();
        let Some(sound) = self.sounds.get(&key) else {
            return false;
        };
        let gain = 0.85;
        play_sound(
            sound,
            PlaySoundParams {
                looped: false,
                volume: gain * self.settings.voice_volume,
            },
        );
        self.voice = Some(VoicePlayback {
            active_key: key,
            character: None,
            gain,
            tween: None,
            ends_at: duration.map(|seconds| now + seconds),
        });
        true
    }

    pub(super) async fn play_voice(&mut self, file: &str, character: Option<&str>) {
        self.stop_voice_faded(0.0);
        let mut candidates = Vec::new();
        if let Some(character) = character {
            candidates.push(
                self.assets
                    .config()
                    .sound_asset("vo", &crate::config::join(character, file)),
            );
        }
        candidates.push(self.assets.config().sound_asset("vo", file));
        if let Some(key) = self.load_first_sound(&candidates).await {
            let duration = self
                .assets
                .read(&key)
                .ok()
                .and_then(|bytes| ogg_duration(&bytes));
            let now = get_time();
            if let Some(sound) = self.sounds.get(&key) {
                let gain = 0.85;
                play_sound(
                    sound,
                    PlaySoundParams {
                        looped: false,
                        volume: gain * self.settings.voice_volume,
                    },
                );
                self.voice = Some(VoicePlayback {
                    active_key: key,
                    character: character.map(str::to_owned),
                    gain,
                    tween: None,
                    ends_at: duration.map(|seconds| now + seconds),
                });
                if let Some(character) = character {
                    self.begin_voice_duck(character, now);
                }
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
        self.stop_loop_voice_faded(character, 0.0);
        let mut candidates = vec![self.assets.config().sound_asset("bgv", file)];
        if let Some(character) = character {
            candidates.push(
                self.assets
                    .config()
                    .sound_asset("vo", &crate::config::join(character, file)),
            );
        }
        candidates.push(self.assets.config().sound_asset("vo", file));
        if let Some(key) = self.load_first_sound(&candidates).await
            && let Some(sound) = self.sounds.get(&key)
        {
            let character = character.unwrap_or_default().to_owned();
            let voice_character = self
                .voice
                .as_ref()
                .and_then(|voice| voice.character.as_deref());
            let effective_gain = loop_voice_effective_gain(&character, voice_character, volume);
            let ducked = effective_gain == 0.0 && volume > 0.0;
            play_sound(
                sound,
                PlaySoundParams {
                    looped,
                    volume: effective_gain * self.settings.voice_volume,
                },
            );
            self.loop_voices.insert(
                character.clone(),
                LoopVoicePlayback {
                    logical_file: file.to_owned(),
                    active_key: key,
                    character,
                    looped,
                    gain: volume,
                    tween: None,
                    ducked,
                },
            );
        }
    }

    pub(super) async fn play_effect(
        &mut self,
        id: i64,
        file: &str,
        looped: bool,
        volume: f32,
        milliseconds: f64,
        continued: bool,
    ) {
        let now = get_time();
        if continued {
            let Some(playback) = self.effects.get_mut(&id) else {
                return;
            };
            if playback.logical_file == file {
                playback.continue_same_target(volume, milliseconds, now);
                return;
            }
        }
        self.stop_effect_faded(id, 0.0);
        let candidates = [
            self.assets.config().sound_asset("se", file),
            self.assets.config().sound_asset("bgv", file),
        ];
        if let Some(key) = self.load_first_sound(&candidates).await
            && let Some(sound) = self.sounds.get(&key)
        {
            let initial_gain = if milliseconds > 0.0 { 0.0 } else { volume };
            play_sound(
                sound,
                PlaySoundParams {
                    looped,
                    volume: initial_gain * self.settings.se_volume,
                },
            );
            let mut playback = EffectPlayback {
                logical_file: file.to_owned(),
                active_key: key,
                gain: initial_gain,
                tween: None,
                continued,
            };
            if milliseconds > 0.0 {
                playback.tween_gain(volume, milliseconds, now, false);
            }
            self.effects.insert(id, playback);
        }
    }

    pub(super) async fn insert_prepared_sound(&mut self, key: String, bytes: &[u8]) {
        if self.sounds.contains_key(&key) {
            return;
        }
        match load_sound_from_bytes(bytes).await {
            Ok(sound) => {
                self.sounds.insert(key, sound);
            }
            Err(error) => eprintln!("[load error] failed to decode sound {key}: {error}"),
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
                // interpolation. These assets are 48 kHz, so prefer a prepared
                // 44.1 kHz WAV. Fall back to the original stream because audio
                // backends differ in which in-memory formats they accept.
                let sound = if let Some(prepared) = prepare_sound_for_quad_snd(&bytes) {
                    match load_sound_from_bytes(&prepared).await {
                        Ok(sound) => Ok(sound),
                        Err(prepared_error) => {
                            eprintln!(
                                "[load error] failed to decode prepared sound {candidate}: {prepared_error}"
                            );
                            load_sound_from_bytes(&bytes).await
                        }
                    }
                } else {
                    load_sound_from_bytes(&bytes).await
                };
                match sound {
                    Ok(sound) => {
                        self.sounds.insert(candidate.clone(), sound);
                    }
                    Err(error) => {
                        eprintln!("[load error] failed to decode sound {candidate}: {error}");
                    }
                }
            }
            if self.sounds.contains_key(candidate) {
                return Some(candidate.clone());
            }
        }
        None
    }

    pub(super) fn stop_bgm(&mut self) {
        let playbacks = self
            .bgm
            .take()
            .into_iter()
            .chain(self.fading_bgms.drain(..));
        for playback in playbacks {
            if let Some(sound) = self.sounds.get(&playback.active_key) {
                stop_sound(sound);
            }
        }
    }

    pub(super) fn stop_voice(&mut self) {
        self.stop_voice_faded(0.0);
    }

    pub(super) fn stop_voice_faded(&mut self, milliseconds: f64) {
        let now = get_time();
        if milliseconds > 0.0 {
            if let Some(voice) = self.voice.as_mut() {
                voice.stop_faded(milliseconds, now);
            }
        } else {
            self.finish_voice(now);
        }
    }

    pub(super) fn stop_background_talk_faded(&mut self, milliseconds: f64) {
        let now = get_time();
        for playback in self.loop_voices.values_mut() {
            if !playback.logical_file.contains("bgv") {
                playback.tween_effective_gain(0.0, milliseconds, now, true);
            }
        }
    }

    pub(super) fn stop_loop_voice_faded(&mut self, character: Option<&str>, milliseconds: f64) {
        let now = get_time();
        if milliseconds > 0.0 {
            for playback in self.loop_voices.values_mut().filter(|playback| {
                character.is_none_or(|character| playback.character == character)
            }) {
                playback.tween_effective_gain(0.0, milliseconds, now, true);
            }
            return;
        }
        let keys = if let Some(character) = character {
            self.loop_voices
                .remove(character)
                .into_iter()
                .map(|playback| playback.active_key)
                .collect::<Vec<_>>()
        } else {
            self.loop_voices
                .drain()
                .map(|(_, playback)| playback.active_key)
                .collect()
        };
        for key in keys {
            if let Some(sound) = self.sounds.get(&key) {
                stop_sound(sound);
            }
        }
    }

    pub(super) fn stop_effect_faded(&mut self, id: i64, milliseconds: f64) {
        let now = get_time();
        if milliseconds > 0.0 {
            if let Some(playback) = self.effects.get_mut(&id) {
                playback.tween_gain(0.0, milliseconds, now, true);
            }
        } else if let Some(playback) = self.effects.remove(&id)
            && let Some(sound) = self.sounds.get(&playback.active_key)
        {
            stop_sound(sound);
        }
    }

    pub(super) fn stop_all_effects_faded(&mut self, milliseconds: f64) {
        if milliseconds > 0.0 {
            let now = get_time();
            for playback in self.effects.values_mut() {
                playback.tween_gain(0.0, milliseconds, now, true);
            }
            return;
        }
        let keys = self
            .effects
            .drain()
            .map(|(_, playback)| playback.active_key)
            .collect::<Vec<_>>();
        for key in keys {
            if let Some(sound) = self.sounds.get(&key) {
                stop_sound(sound);
            }
        }
    }

    pub(super) fn stop_all_audio(&mut self) {
        self.stop_voice_faded(0.0);
        self.stop_loop_voice_faded(None, 0.0);
        self.stop_all_effects_faded(0.0);
        self.stop_bgm();
    }
    pub(super) fn update_audio_playbacks(&mut self) {
        let now = get_time();
        let voice_finished = self.voice.as_ref().is_some_and(|voice| {
            voice.ends_at.is_some_and(|ends_at| now >= ends_at)
                || voice
                    .tween
                    .is_some_and(|tween| tween.stop_when_complete && tween.is_complete(now))
        });
        if voice_finished {
            self.finish_voice(now);
        } else if let Some(voice) = self.voice.as_mut()
            && let Some(sound) = self.sounds.get(&voice.active_key)
        {
            set_sound_volume(sound, voice.gain_at(now) * self.settings.voice_volume);
        }

        self.effects.retain(|_, playback| {
            let gain = playback.gain_at(now);
            if let Some(sound) = self.sounds.get(&playback.active_key) {
                set_sound_volume(sound, gain * self.settings.se_volume);
            }
            let finished = playback
                .tween
                .is_some_and(|tween| tween.stop_when_complete && tween.is_complete(now));
            if finished && let Some(sound) = self.sounds.get(&playback.active_key) {
                stop_sound(sound);
            }
            !finished
        });
        self.loop_voices.retain(|_, playback| {
            let gain = playback.gain_at(now);
            if let Some(sound) = self.sounds.get(&playback.active_key) {
                set_sound_volume(sound, gain * self.settings.voice_volume);
            }
            let finished = playback
                .tween
                .is_some_and(|tween| tween.stop_when_complete && tween.is_complete(now));
            if finished && let Some(sound) = self.sounds.get(&playback.active_key) {
                stop_sound(sound);
            }
            !finished
        });
    }

    fn begin_voice_duck(&mut self, character: &str, now: f64) {
        if self.voice_duck_restore_gain.is_none()
            && let Some(bgm) = self.bgm.as_mut()
        {
            self.voice_duck_restore_gain = Some(bgm.gain);
            bgm.tween_gain(bgm.gain * 0.5, 100.0, now, false);
        }
        for playback in self
            .loop_voices
            .values_mut()
            .filter(|playback| playback.character == character)
        {
            playback.ducked = true;
            playback.tween_effective_gain(0.0, 100.0, now, false);
        }
    }

    fn finish_voice(&mut self, now: f64) {
        let Some(voice) = self.voice.take() else {
            return;
        };
        if let Some(sound) = self.sounds.remove(&voice.active_key) {
            stop_sound(&sound);
        }
        if let Some(gain) = self.voice_duck_restore_gain.take()
            && let Some(bgm) = self.bgm.as_mut()
        {
            bgm.tween_gain(gain, 500.0, now, false);
        }
        if let Some(character) = voice.character.as_deref() {
            for playback in self
                .loop_voices
                .values_mut()
                .filter(|playback| playback.character == character && playback.ducked)
            {
                playback.ducked = false;
                playback.tween_effective_gain(playback.gain, 250.0, now, false);
            }
        }
    }
}

fn update_bgm_playback(
    playback: &mut BgmPlayback,
    sounds: &HashMap<String, Sound>,
    settings_gain: f32,
    now: f64,
) -> bool {
    let gain = playback.gain_at(now);
    if let Some(sound) = sounds.get(&playback.active_key) {
        set_sound_volume(sound, gain * settings_gain);
    }

    if let Some(tween) = playback.tween
        && tween.is_complete(now)
    {
        playback.tween = None;
        if tween.stop_when_complete {
            if let Some(sound) = sounds.get(&playback.active_key) {
                stop_sound(sound);
            }
            return true;
        }
    }

    if playback.continue_at.is_some_and(|at| now >= at) {
        // Schedule the continuation shortly before the intro endpoint. Do not
        // stop the intro here: its final mixer block must finish naturally,
        // otherwise the early handoff itself cuts off the end of the intro.
        let Some(key) = playback.take_continuation_if_due(now) else {
            return true;
        };
        let Some(sound) = sounds.get(&key) else {
            return true;
        };
        play_sound(
            sound,
            PlaySoundParams {
                looped: playback.loop_continuation,
                volume: gain * settings_gain,
            },
        );
        playback.active_key = key;
        playback.continue_at = None;
        playback.loop_continuation = false;
    }
    false
}
