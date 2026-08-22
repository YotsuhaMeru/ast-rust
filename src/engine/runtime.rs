use super::scene::{apply_foreground_to, foreground_changes_composition};
use super::*;

impl Engine {
    pub(super) async fn handle_hotkeys(&mut self) -> Result<()> {
        if key_skip_input_pressed(self.key_skip_target.as_ref()) {
            self.activate_key_skip().await?;
            return Ok(());
        }
        if is_key_pressed(KeyCode::F1) {
            if self.settings_ui.is_some() {
                self.close_settings();
            } else {
                self.settings_ui = Some(SettingsUi { selected: 0 });
                self.auto = false;
                self.skip = false;
            }
        }
        if self.settings_ui.is_some() {
            self.handle_settings_input();
            return Ok(());
        }
        if self.wait == WaitState::Choice {
            self.handle_choice_input().await;
            return Ok(());
        }
        if is_mouse_button_pressed(MouseButton::Left)
            && let Some(button) = self.external_link_button.as_ref()
            && button.rect.contains(mouse_stage_position(
                self.stage_size().x,
                self.stage_size().y,
            ))
            && let Err(error) = open_external_url(&button.url)
        {
            self.status = format!("Failed to open external link: {error}");
        }
        if is_key_pressed(KeyCode::Escape) {
            self.stop_all_audio();
            self.wait = WaitState::End;
        }
        if is_key_pressed(KeyCode::A) {
            self.auto = !self.auto;
            self.skip = false;
        }
        if is_key_pressed(KeyCode::S) {
            self.skip = !self.skip;
            self.auto = false;
            if self.skip {
                self.stop_voice();
                self.stop_all_effects_faded(0.0);
                self.quake = None;
            }
        }
        if is_key_pressed(KeyCode::H) {
            self.message_visible = !self.message_visible;
        }
        if is_key_pressed(KeyCode::F5) {
            self.save()?;
            self.status = "Quick-saved".to_owned();
        }
        if is_key_pressed(KeyCode::F9) {
            self.load_save().await?;
            self.status = "Quick-loaded".to_owned();
        }
        Ok(())
    }

    pub(super) async fn handle_choice_input(&mut self) {
        let direction =
            i32::from(is_key_pressed(KeyCode::Down)) - i32::from(is_key_pressed(KeyCode::Up));
        if direction != 0 {
            self.focused_choice = if let Some(map) = &self.external_map {
                move_external_map_focus_with_layout(
                    self.focused_choice,
                    &map.markers,
                    direction,
                    &map.layout,
                )
            } else {
                move_choice_focus(self.focused_choice, self.choices.len(), direction)
            };
        }
        if (is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::Space))
            && let Some(choice) = self
                .focused_choice
                .and_then(|index| self.choices.get(index))
                .cloned()
        {
            self.confirm_choice(choice).await;
        }
    }

    pub(super) fn handle_settings_input(&mut self) {
        const ITEM_COUNT: usize = 8;
        let Some(mut ui) = self.settings_ui else {
            return;
        };
        if is_key_pressed(KeyCode::Escape) {
            self.close_settings();
            return;
        }
        if is_key_pressed(KeyCode::Up) {
            ui.selected = ui.selected.saturating_sub(1);
        }
        if is_key_pressed(KeyCode::Down) {
            ui.selected = (ui.selected + 1).min(ITEM_COUNT - 1);
        }
        let stage = self.stage_size();
        let mouse = mouse_stage_position(stage.x, stage.y);
        for index in 0..ITEM_COUNT {
            let row = Rect::new(300.0, 142.0 + index as f32 * 57.0, 680.0, 48.0);
            if row.contains(mouse) {
                ui.selected = index;
                if is_mouse_button_pressed(MouseButton::Left) {
                    self.adjust_setting(index, 1);
                }
            }
        }
        let direction =
            i32::from(is_key_pressed(KeyCode::Right)) - i32::from(is_key_pressed(KeyCode::Left));
        if direction != 0 {
            self.adjust_setting(ui.selected, direction);
        }
        if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::Space) {
            if ui.selected == ITEM_COUNT - 1 {
                self.close_settings();
                return;
            }
            self.adjust_setting(ui.selected, 1);
        }
        self.settings_ui = Some(ui);
    }

    pub(super) fn adjust_setting(&mut self, index: usize, direction: i32) {
        let direction = direction as f32;
        match index {
            0 => {
                self.settings.bgm_volume =
                    (self.settings.bgm_volume + direction * 0.05).clamp(0.0, 1.0)
            }
            1 => {
                self.settings.voice_volume =
                    (self.settings.voice_volume + direction * 0.05).clamp(0.0, 1.0)
            }
            2 => {
                self.settings.se_volume =
                    (self.settings.se_volume + direction * 0.05).clamp(0.0, 1.0)
            }
            3 => self.settings.instant_text = !self.settings.instant_text,
            4 => {
                self.settings.text_characters_per_second =
                    (self.settings.text_characters_per_second + direction * 5.0).clamp(5.0, 120.0)
            }
            5 => {
                self.settings.auto_no_voice_wait = (self.settings.auto_no_voice_wait
                    + f64::from(direction) * 0.25)
                    .clamp(0.0, 10.0)
            }
            6 => self.settings.show_debug_info = !self.settings.show_debug_info,
            _ => {}
        }
        self.apply_live_volumes();
    }

    pub(super) fn apply_live_volumes(&self) {
        let now = get_time();
        for playback in self.bgm.iter().chain(&self.fading_bgms) {
            if let Some(sound) = self.sounds.get(&playback.active_key) {
                set_sound_volume(sound, playback.gain_at(now) * self.settings.bgm_volume);
            }
        }
        if let Some(voice) = &self.voice
            && let Some(sound) = self.sounds.get(&voice.active_key)
        {
            set_sound_volume(sound, voice.gain_at(now) * self.settings.voice_volume);
        }
        for playback in self.loop_voices.values() {
            if let Some(sound) = self.sounds.get(&playback.active_key) {
                set_sound_volume(sound, playback.gain_at(now) * self.settings.voice_volume);
            }
        }
        for playback in self.effects.values() {
            if let Some(sound) = self.sounds.get(&playback.active_key) {
                set_sound_volume(sound, playback.gain_at(now) * self.settings.se_volume);
            }
        }
    }

    pub(super) fn close_settings(&mut self) {
        self.settings_ui = None;
        match self.settings.save(&settings_path(&self.assets)) {
            Ok(()) => self.status = "Settings saved".to_owned(),
            Err(error) => self.status = format!("Failed to save settings: {error}"),
        }
    }

    pub(super) fn message_character_count(&self) -> usize {
        self.dialogue
            .as_ref()
            .map_or(0, |line| line.text.chars().count())
    }

    pub(super) fn visible_message_characters(&self) -> usize {
        let total = self.message_character_count();
        if self.settings.instant_text {
            return total;
        }
        let elapsed = (get_time() - self.message_started).max(0.0);
        ((elapsed * f64::from(self.settings.text_characters_per_second)) as usize).min(total)
    }

    pub(super) fn message_fully_visible(&self) -> bool {
        self.visible_message_characters() >= self.message_character_count()
    }

    pub(super) fn auto_dialogue_ready(&self) -> bool {
        if let Some(voice_ends_at) = self.voice.as_ref().and_then(|voice| voice.ends_at) {
            return get_time() >= voice_ends_at;
        }
        self.message_fully_visible()
            && get_time()
                >= self.message_started
                    + self.text_display_duration()
                    + self.settings.auto_no_voice_wait
    }

    pub(super) fn text_display_duration(&self) -> f64 {
        if self.settings.instant_text {
            0.0
        } else {
            self.message_character_count() as f64
                / f64::from(self.settings.text_characters_per_second)
        }
    }

    pub(super) fn schedule_delayed_message_events(&mut self) {
        self.delayed_message_events.clear();
        let Some(dialogue) = self.dialogue.as_ref() else {
            return;
        };
        let voiced = dialogue.voice_file.is_some();
        let marker_seconds = self.voice.as_ref().and_then(|voice| {
            let audio = self.assets.read(&voice.active_key).ok()?;
            let sample_rate = audio::ogg_sample_rate(&audio)?;
            let sli_key = format!("{}.sli", voice.active_key);
            if !self.assets.contains(&sli_key) {
                return None;
            }
            let sli = self.assets.read(&sli_key).ok()?;
            Some(
                audio::sli_label_positions(&sli)
                    .into_iter()
                    .map(|position| position as f64 / f64::from(sample_rate))
                    .collect::<Vec<_>>(),
            )
        });
        self.delayed_message_events = dialogue
            .delayed_commands
            .iter()
            .map(|event| {
                let seconds = marker_seconds
                    .as_ref()
                    .and_then(|times| {
                        event
                            .marker
                            .checked_sub(1)
                            .and_then(|index| times.get(index))
                    })
                    .copied()
                    .unwrap_or_else(|| {
                        if voiced {
                            event.marker as f64
                        } else {
                            event.marker.saturating_sub(1) as f64
                        }
                    });
                DelayedMessageEvent {
                    deadline: self.message_started + seconds,
                    commands: event.commands.clone(),
                }
            })
            .collect();
    }

    pub(super) fn update_delayed_message_events(&mut self) {
        let now = get_time();
        while self
            .delayed_message_events
            .front()
            .is_some_and(|event| self.skip || now >= event.deadline)
        {
            let event = self
                .delayed_message_events
                .pop_front()
                .expect("front event was present");
            for command in event.commands {
                if command.name == "fg" && command.integer("mode") == Some(3) {
                    self.apply_foreground_command(&command);
                    refresh_active_message_portrait(
                        &mut self.active_portrait,
                        &self.portrait_candidates,
                        command.string("ch"),
                    );
                } else {
                    apply_delayed_message_portrait(
                        &mut self.active_portrait,
                        &mut self.portrait_candidates,
                        &command,
                    );
                }
            }
        }
    }

    pub(super) fn should_advance(&mut self) -> bool {
        if self.settings_ui.is_some() {
            return false;
        }
        if self.wait == WaitState::Choice || self.wait == WaitState::End {
            return false;
        }
        if self.wait == WaitState::None {
            return true;
        }
        let now = get_time();
        if let WaitState::Timed(deadline) = self.wait {
            return self.skip || now >= deadline;
        }
        let mouse_clicked = is_mouse_button_pressed(MouseButton::Left);
        let external_link_clicked = mouse_clicked
            && self.external_link_button.as_ref().is_some_and(|button| {
                let stage = self.stage_size();
                button.rect.contains(mouse_stage_position(stage.x, stage.y))
            });
        let clicked = is_key_pressed(KeyCode::Space)
            || is_key_pressed(KeyCode::Enter)
            || (mouse_clicked && !external_link_clicked);
        if self.wait == WaitState::Transition {
            let Some(effect) = self.transition.as_ref() else {
                self.wait = WaitState::None;
                return true;
            };
            let finished = transition_progress(effect.started, effect.duration, now) >= 1.0;
            let input_skip = effect.input == TransitionInput::Enabled && (clicked || self.skip);
            if finished || input_skip {
                self.finish_transition_wait(now, input_skip);
                return self.wait == WaitState::None;
            }
            return false;
        }
        if clicked && !self.message_fully_visible() {
            self.message_started = f64::NEG_INFINITY;
            return false;
        }
        clicked || self.skip || (self.auto && self.auto_dialogue_ready())
    }

    pub(super) async fn advance(&mut self) -> Result<()> {
        self.stop_voice();
        self.wait = WaitState::None;
        self.dialogue = None;
        self.active_portrait = None;
        self.delayed_message_events.clear();
        loop {
            if self.position.block >= self.script.blocks.len() {
                self.stop_all_audio();
                self.wait = WaitState::End;
                return Ok(());
            }
            let block = &self.script.blocks[self.position.block];
            if self.position.command >= block.commands.len() {
                self.position.block += 1;
                self.position.command = 0;
                continue;
            }
            let command = block.commands[self.position.command].clone();
            self.position.command += 1;
            if self.execute(command).await? {
                return Ok(());
            }
        }
    }

    pub(super) async fn execute(&mut self, command: Command) -> Result<bool> {
        match command.name.as_str() {
            "text" => {
                // Native clickPrepare expands the asynchronous image buffer before
                // entering each dialogue wait. Without this, sync=0 EV differences
                // remain pending after the first image and never reach the screen.
                self.flush_pending_scene_for_wait();
                self.message_visible = true;
                self.dialogue = self.script.dialogue_for_block(self.position.block).cloned();
                self.active_portrait = self.dialogue.as_ref().and_then(|line| {
                    self.portrait_candidates
                        .get(&line.speaker)
                        .or_else(|| {
                            line.voice_character
                                .as_ref()
                                .and_then(|character| self.portrait_candidates.get(character))
                        })
                        .cloned()
                });
                self.message_started = get_time();
                if !self.skip
                    && let Some(line) = &self.dialogue
                {
                    let voice_file = line.voice_file.clone();
                    let voice_character = line.voice_character.clone();
                    if let Some(file) = voice_file {
                        self.play_voice(&file, voice_character.as_deref()).await;
                    }
                }
                self.schedule_delayed_message_events();
                self.wait = WaitState::Dialogue;
                self.auto_started = get_time();
                return Ok(true);
            }
            "bg" => {
                if self.apply_background_command(&command) {
                    return Ok(true);
                }
            }
            "fg" => self.apply_foreground_command(&command),
            "fgf" => self.apply_framed_foreground_command(&command),
            "fgfact" => self.start_framed_foreground_animation(&command),
            "fgact" => self.start_foreground_animation(&command),
            "cgact" => self.start_background_animation(&command),
            "quake" => self.start_quake(&command),
            "flash" => self.start_flash(&command),
            "trans" | "extrans" => {
                if self.start_transition(&command) {
                    return Ok(true);
                }
            }
            "colortone" => self.set_color_tone(&command),
            "movie" => {
                if let Some(file) = command.string("file") {
                    let _ = self.play_movie(file).await;
                }
            }
            "brandlogo" => {
                if command
                    .string("cond")
                    .is_none_or(|condition| evaluate_flag_condition(&self.flags, condition))
                    && self.apply_brand_logo_command(&command).await?
                {
                    return Ok(true);
                }
            }
            "staffroll" => {
                if let Some(character) = command.string("ch").or_else(|| command.string("route")) {
                    self.play_staff_roll(character).await;
                } else {
                    self.warn_unsupported(&command);
                }
            }
            "ex" if command.string("func") == Some("wait") => {
                // Artemis' ex wait runs image_loop before eqwait when asynchronous
                // image commands are buffered. Present that composition here so an
                // id-based bg (such as an eyecatch) is visible during the wait.
                self.flush_pending_scene_for_wait();
                let milliseconds = command.number("time").unwrap_or(0.0).max(0.0);
                if !self.skip && milliseconds > 0.0 {
                    self.wait = WaitState::Timed(get_time() + milliseconds / 1000.0);
                    return Ok(true);
                }
            }
            // Native route scripts use this hook to hide their optional social-feed
            // overlay before returning. The runtime has no such overlay, so mode=0
            // is an explicit compatibility no-op rather than an unknown command.
            "ex" if command.string("func") == Some("tweet")
                && command.integer("mode") == Some(0) => {}
            "eval" => {
                if let Some(expression) = command.string("exp")
                    && !evaluate_flag_expression(&mut self.flags, expression)
                {
                    self.warn_unsupported(&command);
                }
            }
            // `evset` updates the persistent event/CG unlock tables in Artemis.
            // Keep both identifiers because titles consult either the set name or
            // the concrete file when constructing their gallery.
            "evset" if command.integer("lock") != Some(1) => {
                for unlock in [command.string("set"), command.string("file")]
                    .into_iter()
                    .flatten()
                {
                    self.unlocked_scenes.insert(unlock.to_owned());
                }
            }
            "evset" => {}
            "scene" | "sceneend" => match scene_unlock_name(&command) {
                Ok(Some(scene)) => {
                    self.unlocked_scenes.insert(scene.to_owned());
                }
                Ok(None) => {}
                Err(()) => self.warn_unsupported(&command),
            },
            // The native command opens optional post-route UI. This runtime does not
            // implement that system UI, but must honor its condition and continue.
            "exdlg" => {
                let _enabled = command
                    .string("cond")
                    .is_none_or(|condition| evaluate_flag_condition(&self.flags, condition));
            }
            "savetitle" => {
                self.save_title = command
                    .string("title")
                    .or_else(|| command.string("text"))
                    .unwrap_or_default()
                    .to_owned();
            }
            // These commands clear caches, optional notification/message UI, or
            // the engine's dummy-click marker. This runtime retains none of them.
            "ntclear" | "cacheclear" | "exclick" => {}
            // Henpri uses scripted autoplay around hands-free event sequences.
            // Its native tag directly enters/leaves automode, which maps to the
            // runtime's existing automatic dialogue progression flag.
            "autoplay" => {
                self.auto = command.string("mode") != Some("stop");
                self.auto_started = get_time();
            }
            // Background-talk voice uses the loop-voice subsystem, but native
            // `bgt_stop` deliberately preserves ambient files containing `bgv`.
            "bgtstop" => {
                let milliseconds = if self.skip {
                    0.0
                } else {
                    command.number("time").unwrap_or(0.0).max(0.0)
                };
                self.stop_background_talk_faded(milliseconds);
            }
            "addbtn" => {
                self.external_link_button = external_link_button(&command);
            }
            "keyskip" => {
                self.key_skip_target = key_skip_target(&command);
            }
            "skipstop" => {
                self.skip = false;
            }
            "line" if command.string("mode") == Some("del") => {}
            "cgdel" => self.apply_background_layer_deletion(&command),
            "bgm" => {
                let milliseconds = if self.skip {
                    0.0
                } else {
                    command
                        .number("time")
                        .unwrap_or(self.assets.config().bgm_fade_milliseconds as f64)
                        .max(0.0)
                };
                if command.integer("stop") == Some(1) {
                    self.stop_bgm_faded(milliseconds);
                } else if let Some(file) = command.string("file").or_else(|| command.string("0")) {
                    let looped = command.integer("loop") != Some(0);
                    // bgm_play uses scr.bgm.vol before replacing scr.bgm, so an
                    // omitted vol inherits the previous logical BGM's target gain.
                    let current_gain = self.bgm.as_ref().map_or(1.0, |playback| playback.gain);
                    let gain = command
                        .number("vol")
                        .map(|value| (value as f32 / 100.0).clamp(0.0, 1.0))
                        .unwrap_or(current_gain);
                    let play_milliseconds = if self.skip {
                        0.0
                    } else {
                        command.number("time").unwrap_or(0.0).max(0.0)
                    };
                    let pan = command
                        .number("pan")
                        .map(|value| (value as f32 / 100.0).clamp(-1.0, 1.0));
                    self.play_bgm(file, looped, gain, play_milliseconds, pan)
                        .await;
                }
            }
            "mbgm" | "chmbgm" => {
                let file = if command.name == "mbgm" {
                    command.string("default").or_else(|| {
                        command
                            .string("file")
                            .and_then(|files| files.split(',').next())
                    })
                } else {
                    command.string("file")
                };
                if let Some(file) = file {
                    let milliseconds = if self.skip {
                        0.0
                    } else {
                        command.number("time").unwrap_or(0.0).max(0.0)
                    };
                    let gain = command
                        .number("vol")
                        .map(|value| (value as f32 / 100.0).clamp(0.0, 1.0))
                        .unwrap_or(1.0);
                    let pan = command
                        .number("pan")
                        .map(|value| (value as f32 / 100.0).clamp(-1.0, 1.0));
                    self.play_bgm(file, true, gain, milliseconds, pan).await;
                }
            }
            "mbgmstop" => {
                let milliseconds = if self.skip {
                    0.0
                } else {
                    command
                        .number("time")
                        .unwrap_or(self.assets.config().bgm_fade_milliseconds as f64)
                        .max(0.0)
                };
                self.stop_bgm_faded(milliseconds);
            }
            "bgm_fade" | "bgmfade" => {
                let milliseconds = if self.skip {
                    0.0
                } else {
                    command
                        .number("time")
                        .unwrap_or(self.assets.config().bgm_fade_milliseconds as f64)
                        .max(0.0)
                };
                let gain = command
                    .number("vol")
                    .map(|value| (value as f32 / 100.0).clamp(0.0, 1.0))
                    .unwrap_or(1.0);
                self.fade_bgm(gain, milliseconds);
            }
            "se" => {
                let id = command.integer("id").unwrap_or(1);
                let milliseconds = if self.skip {
                    0.0
                } else {
                    command.number("time").unwrap_or(0.0).max(0.0)
                };
                if command.integer("stop") == Some(1) {
                    if id < 0 {
                        self.stop_all_effects_faded(milliseconds);
                    } else {
                        self.stop_effect_faded(id, milliseconds);
                    }
                } else if !self.skip
                    && let Some(file) = command.string("file")
                {
                    let looped = command.integer("loop") == Some(1);
                    let volume = command
                        .number("vol")
                        .map(|value| (value as f32 / 100.0).clamp(0.0, 1.0))
                        .unwrap_or(0.7);
                    self.play_effect(
                        id,
                        file,
                        looped,
                        volume,
                        milliseconds,
                        command.integer("cont") == Some(1),
                    )
                    .await;
                }
            }
            "lvo" => {
                let character = command.string("ch");
                if command.integer("stop") == Some(1) {
                    let milliseconds = if self.skip {
                        0.0
                    } else {
                        command.number("time").unwrap_or(0.0).max(0.0)
                    };
                    self.stop_loop_voice_faded(character, milliseconds);
                } else if let Some(file) = command.string("file") {
                    let looped = command.integer("loop") != Some(0);
                    let volume = command
                        .number("vol")
                        .map(|value| (value as f32 / 100.0).clamp(0.0, 1.0))
                        .unwrap_or(0.7);
                    self.play_loop_voice(file, character, looped, volume).await;
                }
            }
            "vo2" => {
                if !self.skip
                    && let Some(file) = command.string("file")
                {
                    self.play_voice(file, command.string("ch")).await;
                }
            }
            "sysvo" => match system_voice_action(&command, self.skip) {
                SystemVoiceAction::Stop { milliseconds } => {
                    self.stop_voice_faded(milliseconds);
                }
                SystemVoiceAction::Play { group } => {
                    if !self.skip {
                        self.play_system_voice(group).await;
                    }
                }
                SystemVoiceAction::None => self.warn_unsupported(&command),
            },
            "vostop" => {
                let milliseconds = if self.skip {
                    0.0
                } else {
                    command.number("time").unwrap_or(0.0).max(0.0)
                };
                self.stop_voice_faded(milliseconds);
            }
            "select" => {
                if command.is_external_map_select() {
                    self.pending_choices.clear();
                    let composite_path =
                        crate::config::join(&self.assets.config().ui_directory("ja"), "mw/map.ipt");
                    let composite_source = self.assets.read_shift_jis_string(&composite_path).ok();
                    let layout = ExternalMapLayout::from_metadata(
                        self.assets.config(),
                        composite_source.as_deref(),
                    );
                    let (choices, markers) = external_map_content_with_layout(&self.flags, &layout);
                    self.choices = choices;
                    self.focused_choice = None;
                    self.choice_mouse_position = None;
                    let background = self.assets.config().ui_asset("ja", &layout.background_file);
                    let sprites = self.assets.config().ui_asset("ja", &layout.sprites_file);
                    self.external_map = (self.assets.contains(&background)
                        && self.assets.contains(&sprites))
                    .then_some(ExternalMapState {
                        background,
                        sprites,
                        markers,
                        layout,
                    });
                    if self.choices.is_empty() {
                        self.stop_all_audio();
                        self.wait = WaitState::End;
                    } else {
                        if self.external_map.is_some() {
                            self.play_bgm("bgm021", true, 1.0, 0.0, None).await;
                        }
                        self.wait = WaitState::Choice;
                    }
                    return Ok(true);
                } else if command.is_choice_option() {
                    let label = command.string("label").map(str::to_owned);
                    let file = command.string("file").map(str::to_owned);
                    let choice_index = self.pending_choices.len();
                    let localized_caption =
                        self.choice_caption(choice_index, label.as_deref(), file.as_deref());
                    let caption = choice_option_caption(&command, localized_caption);
                    self.pending_choices.push(Choice {
                        text: caption,
                        target_file: file,
                        target_label: label,
                        expression: command.string("exp").map(str::to_owned),
                        condition: command.string("cond").map(str::to_owned),
                        number: choice_index + 1,
                    });
                } else if !self.pending_choices.is_empty() {
                    let choices: Vec<_> = std::mem::take(&mut self.pending_choices)
                        .into_iter()
                        .filter(|choice| {
                            choice.condition.as_deref().is_none_or(|condition| {
                                evaluate_flag_condition(&self.flags, condition)
                            })
                        })
                        .collect();
                    if let Some(number) =
                        auto_choice_number(command.integer("auto"), self.settings.finish01)
                        && let Some(choice) = choice_by_number(&choices, number)
                    {
                        self.confirm_choice(choice).await;
                    } else if !choices.is_empty() {
                        self.choices = choices;
                        self.focused_choice = None;
                        self.choice_mouse_position = None;
                        self.wait = WaitState::Choice;
                        return Ok(true);
                    }
                }
            }
            "excall" | "selback" => {
                if command.name == "excall"
                    && command
                        .string("cond")
                        .is_none_or(|condition| evaluate_flag_condition(&self.flags, condition))
                {
                    if let Some(file) = command.string("file") {
                        self.switch_script(file, command.string("label")).await?;
                    } else if let Some(label) = command.string("label") {
                        self.jump_label(label);
                    }
                }
            }
            "jump" => {
                if let Some(file) = command.string("file") {
                    self.switch_script(file, command.string("label")).await?;
                } else if let Some(label) = command.string("label") {
                    self.jump_label(label);
                }
            }
            "msgoff" => self.message_visible = false,
            "msgon" => self.message_visible = true,
            // `user` dispatches optional game-specific UI hooks in native Lua. The
            // scenario-visible contract is conditional execution followed by normal
            // continuation; unsupported overlays must not alter cross-game flow.
            "user" => {
                let _enabled = command
                    .string("cond")
                    .is_none_or(|condition| evaluate_flag_condition(&self.flags, condition));
            }
            "return" | "title" | "タイトル" => {
                self.stop_all_audio();
                self.wait = WaitState::End;
                return Ok(true);
            }
            _ => self.warn_unsupported(&command),
        }
        Ok(false)
    }

    pub(super) fn warn_unsupported(&mut self, command: &Command) {
        let warning = unsupported_warning(command);
        if warning_is_new(
            &mut self.unsupported_warnings,
            &self.script_name,
            &warning.key,
        ) {
            eprintln!(
                "[WARN] game={:?} unsupported runtime feature: script={:?} block={} command={}: {}",
                self.assets.config().game_title,
                self.script_name,
                self.position.block + 1,
                self.position.command,
                warning.message
            );
        }
    }

    pub(super) async fn activate_key_skip(&mut self) -> Result<()> {
        let Some(target) = self.key_skip_target.take() else {
            return Ok(());
        };
        self.wait = WaitState::None;
        if let Some(file) = target.file {
            self.switch_script(&file, target.label.as_deref()).await?;
        } else if let Some(label) = target.label {
            self.jump_label(&label);
        }
        Ok(())
    }

    pub(super) async fn apply_brand_logo_command(&mut self, command: &Command) -> Result<bool> {
        if let Some(mode) = command.string("mode") {
            let texture = self.resolve_image(mode, ":bg/");
            if texture.is_none() {
                self.status = format!("Brand-logo base asset not found: {mode}");
            }
            self.brand_logo = Some(BrandLogoState {
                texture,
                wait_milliseconds: command.number("wait").unwrap_or(2_500.0).max(0.0),
            });
            let milliseconds = command.number("time").unwrap_or(1_000.0).max(0.0);
            if !self.skip && milliseconds > 0.0 {
                self.wait = WaitState::Timed(get_time() + milliseconds / 1000.0);
                return Ok(true);
            }
            return Ok(false);
        }

        let Some(file) = command.string("file") else {
            self.brand_logo = None;
            return Ok(false);
        };
        let system_voice_playing = if let Some(group) = command.string("sysvo") {
            self.play_system_voice(group).await
        } else {
            false
        };
        let movie_mode = command.integer("movie").unwrap_or(0);
        if movie_mode != 0 {
            let preferred_extension = (movie_mode == 2).then_some("ogv");
            if self
                .play_movie_with_extension(file, preferred_extension, system_voice_playing)
                .await
                && self.key_skip_target.is_some()
            {
                self.activate_key_skip().await?;
            }
            return Ok(false);
        }

        let key = self.assets.config().ui_asset("ja", file);
        if !self.assets.contains(&key) {
            self.status = format!("Brand-logo asset not found: {key}");
            self.warn_unsupported(command);
            return Ok(false);
        }
        let wait_milliseconds = self
            .brand_logo
            .as_ref()
            .map_or(2_500.0, |state| state.wait_milliseconds);
        self.brand_logo = Some(BrandLogoState {
            texture: Some(key),
            wait_milliseconds,
        });
        if !self.skip && wait_milliseconds > 0.0 {
            self.wait = WaitState::Timed(get_time() + wait_milliseconds / 1000.0);
            return Ok(true);
        }
        Ok(false)
    }

    pub(super) fn apply_background_command(&mut self, command: &Command) -> bool {
        let Some(file) = command.string("file") else {
            return false;
        };
        let path = command.string("path").unwrap_or(":bg/");
        let video = (command.integer("movie") == Some(1))
            .then(|| resolve_layer_video_path(&self.assets, file, path))
            .flatten();
        let image = video
            .is_none()
            .then(|| self.resolve_image(file, path))
            .flatten();
        let animation = (video.is_none() && image.is_none())
            .then(|| self.resolve_image_animation(file, path))
            .flatten();
        let composite = (video.is_none() && image.is_none() && animation.is_none())
            .then(|| self.resolve_image_composite(file, path))
            .flatten();
        if video.is_none() && image.is_none() && animation.is_none() && composite.is_none() {
            // A missing asset must not erase either the displayed or pending scene.
            self.status = format!("Background asset not found: {path}{file}");
            self.warn_unsupported(command);
            return false;
        }

        let synchronous = background_command_is_synchronous(command);
        let source = synchronous.then(|| self.scene_snapshot());
        // Native image_bg expands an existing asynchronous image buffer with
        // image_loop(true) before installing a synchronous background. Both
        // mutations therefore belong to the synchronous command's destination.
        let mut scene = self.take_pending_scene();
        if let Some(mut layer) = background_layer_from_command_with_skip(command, self.skip) {
            if let Some(animation) = animation {
                attach_image_animation(&mut layer, command, animation);
            }
            if let Some(composite) = composite {
                attach_image_composite(&mut layer, command, composite);
            }
            apply_background_layer_to(&mut scene.background_layers, layer);
        } else if let Some(mut layer) = base_background_layer_from_command(command, self.skip) {
            if let Some(animation) = animation {
                attach_image_animation(&mut layer, command, animation);
            }
            if let Some(composite) = composite {
                attach_image_composite(&mut layer, command, composite);
            }
            scene.background = None;
            scene.base_background_layer = Some(layer);
            scene.background_layers.clear();
            scene.foregrounds.clear();
            scene.framed_foregrounds.clear();
        }
        if let Some(source) = source {
            let now = get_time();
            prepare_pending_scene_for_presentation(&source, &mut scene, now);
            self.install_scene(scene);
            self.begin_synchronous_background_transition(source, command, now)
        } else {
            self.pending_scene_snapshot = Some(scene);
            false
        }
    }

    pub(super) fn apply_foreground_command(&mut self, command: &Command) {
        let synchronous = image_command_is_synchronous(command);
        let immediate = !synchronous
            && self.pending_scene_snapshot.is_none()
            && !foreground_changes_scene_composition(&self.scene_snapshot(), command);
        let source = synchronous.then(|| self.scene_snapshot());
        let mut scene = if synchronous || immediate {
            self.scene_snapshot()
        } else {
            self.take_pending_scene()
        };
        apply_foreground_to(
            &mut scene.foregrounds,
            &mut self.portrait_candidates,
            command,
        );
        if let Some(character) = command.string("ch") {
            attach_foreground_to_frame(
                &mut scene.framed_foregrounds,
                &mut scene.foregrounds,
                character,
                self.stage_size().x / 2.0,
            );
        }
        if immediate {
            // Native Artemis presents type/face replacements at the next draw boundary.
            // Only scene composition changes wait for an explicit transition command.
            self.install_scene(scene);
        } else {
            self.finish_image_mutation(scene, source);
        }
    }

    pub(super) fn apply_framed_foreground_command(&mut self, command: &Command) {
        let synchronous = image_command_is_synchronous(command);
        let source = synchronous.then(|| self.scene_snapshot());
        let mut scene = if synchronous {
            self.scene_snapshot()
        } else {
            self.take_pending_scene()
        };
        if !apply_framed_foreground_to(
            self.assets.config(),
            &mut scene.framed_foregrounds,
            &mut scene.foregrounds,
            command,
            get_time(),
        ) && command.integer("mode") != Some(-1)
        {
            self.warn_unsupported(command);
            return;
        }
        self.finish_image_mutation(scene, source);
    }

    pub(super) fn apply_background_layer_deletion(&mut self, command: &Command) {
        let synchronous = image_command_is_synchronous(command);
        let source = synchronous.then(|| self.scene_snapshot());
        let mut scene = if synchronous {
            self.scene_snapshot()
        } else {
            self.take_pending_scene()
        };
        if command.integer("id").unwrap_or(-1) < 0 {
            scene.background_layers.clear();
            self.background_layer_animations.clear();
        } else if let Some(id) = command.integer("id") {
            scene.background_layers.retain(|layer| layer.id != id);
            self.background_layer_animations
                .retain(|animation| animation.id != id);
        }
        self.finish_image_mutation(scene, source);
    }

    pub(super) fn start_framed_foreground_animation(&mut self, command: &Command) {
        let frame_name = command.string("frame").unwrap_or("frame_rt");
        let Some(frame) = self
            .framed_foregrounds
            .iter_mut()
            .find(|frame| frame.frame == frame_name)
        else {
            return;
        };
        let action = command.string("act").unwrap_or("quake");
        if matches!(action, "停止" | "stopact") {
            self.framed_foreground_animations.remove(frame_name);
            return;
        }
        if action == "移動" {
            frame.frame_x += command.number("x").unwrap_or(0.0) as f32;
            frame.frame_y += command.number("y").unwrap_or(0.0) as f32;
            frame.entry_x = -(command.number("x").unwrap_or(0.0) as f32);
            frame.entry_y = -(command.number("y").unwrap_or(0.0) as f32);
            frame.started = get_time();
            frame.duration = command.number("time").unwrap_or(0.0).max(1.0) / 1000.0;
            return;
        }
        let (mapped_action, default_size, multiplier) = match action {
            "浮遊" => ("ud", 10.0, 4.0),
            "浮遊横" => ("rlr", 10.0, 4.0),
            "振動上" => ("びっくり", 10.0, 2.0),
            _ => match foreground_animation_defaults(action) {
                Some((_, size)) => (action, size, 1.0),
                None => {
                    self.warn_unsupported(command);
                    return;
                }
            },
        };
        let segment_time = command.number("time").unwrap_or(2_000.0).max(1.0);
        let loops = command.number("loop").unwrap_or(1.0).max(1.0);
        let cycle_duration = segment_time * multiplier / 1000.0;
        self.framed_foreground_animations.insert(
            frame_name.to_owned(),
            LayerAnimation {
                id: command.integer("fg").unwrap_or_default(),
                action: mapped_action.to_owned(),
                started: get_time(),
                duration: cycle_duration * loops,
                cycle_duration,
                size: command.number("size").unwrap_or(default_size) as f32,
            },
        );
    }

    pub(super) fn start_foreground_animation(&mut self, command: &Command) {
        let id = command.integer("id").unwrap_or(20);
        let action = command.string("act").unwrap_or("quake");
        if matches!(action, "移動" | "アクション") {
            let now = get_time();
            let had_pending_scene = self.pending_scene_snapshot.is_some();
            let mut scene = self.take_pending_scene();
            if !apply_foreground_movement_to(&mut scene.foregrounds, command, now, self.skip) {
                return;
            }
            if had_pending_scene {
                self.pending_scene_snapshot = Some(scene);
            } else {
                self.install_scene(scene);
            }
            return;
        }
        if !self.foregrounds.iter().any(|layer| layer.id == id) {
            return;
        }
        if matches!(action, "停止" | "stopact") {
            self.layer_animations.retain(|animation| animation.id != id);
            return;
        }
        let Some((default_time, default_size)) = foreground_animation_defaults(action) else {
            self.warn_unsupported(command);
            return;
        };
        let segment_time = command.number("time").unwrap_or(default_time).max(1.0);
        let cycle_duration = foreground_animation_duration(action, segment_time) / 1000.0;
        let loops = command.integer("loop").unwrap_or(1);
        let duration = if loops < 0 {
            f64::INFINITY
        } else {
            cycle_duration * loops.max(1) as f64
        };
        self.layer_animations.retain(|animation| animation.id != id);
        self.layer_animations.push(LayerAnimation {
            id,
            action: action.to_owned(),
            started: get_time(),
            duration,
            cycle_duration,
            size: command
                .number("size")
                .or_else(|| command.number("y"))
                .unwrap_or(default_size) as f32,
        });
    }

    pub(super) fn start_background_animation(&mut self, command: &Command) {
        let action = command.string("act").unwrap_or("quake");
        if action == "移動" {
            let now = get_time();
            let had_pending_scene = self.pending_scene_snapshot.is_some();
            let mut scene = self.take_pending_scene();
            if !apply_background_movement_to(
                &mut scene.base_background_layer,
                &mut scene.background_layers,
                command,
                now,
                self.skip,
            ) {
                return;
            }
            if had_pending_scene {
                self.pending_scene_snapshot = Some(scene);
            } else {
                self.install_scene(scene);
            }
            return;
        }

        let id = command.integer("id").unwrap_or(0);
        if matches!(action, "停止" | "stopact") {
            self.background_layer_animations
                .retain(|animation| animation.id != id);
            return;
        }
        let level = command.number("lv").map(|level| level as f32);
        if !self
            .background_layers
            .iter()
            .any(|layer| layer.id == id && level.is_none_or(|level| layer.level == level))
        {
            return;
        }
        let Some((default_time, default_size)) = foreground_animation_defaults(action) else {
            self.warn_unsupported(command);
            return;
        };
        let segment_time = command.number("time").unwrap_or(default_time).max(1.0);
        let cycle_duration = foreground_animation_duration(action, segment_time) / 1000.0;
        let loops = command.integer("loop").unwrap_or(1);
        let duration = if loops < 0 {
            f64::INFINITY
        } else {
            cycle_duration * loops.max(1) as f64
        };
        self.background_layer_animations
            .retain(|animation| animation.id != id);
        self.background_layer_animations.push(LayerAnimation {
            id,
            action: action.to_owned(),
            started: get_time(),
            duration,
            cycle_duration,
            size: command
                .number("size")
                .or_else(|| command.number("y"))
                .unwrap_or(default_size) as f32,
        });
    }

    pub(super) fn start_quake(&mut self, command: &Command) {
        if command.integer("stop") == Some(1) || self.skip {
            self.quake = None;
            return;
        }
        let step = command.number("time").unwrap_or(60.0).max(1.0);
        let loops = command.number("loop").unwrap_or(10.0).max(1.0);
        let size = command.number("size").unwrap_or(6.0) as f32;
        self.quake = Some(QuakeEffect {
            started: get_time(),
            duration: step * loops / 1000.0,
            width: command.number("w").unwrap_or(size as f64) as f32,
            height: command.number("h").unwrap_or(size as f64) as f32,
        });
    }

    pub(super) fn start_flash(&mut self, command: &Command) {
        if command.string("mode") == Some("stop") {
            self.flash = None;
            return;
        }
        self.flash = Some(FlashEffect {
            started: get_time(),
            duration: command.number("time").unwrap_or(100.0).max(1.0) / 1000.0,
            color: parse_hex_color(command.string("color").unwrap_or("ffffff")),
            alpha: (command.number("alpha").unwrap_or(255.0) as f32 / 255.0).clamp(0.0, 1.0),
            loops: command.integer("loop").unwrap_or(1).max(1) as u32,
        });
    }

    pub(super) fn scene_snapshot(&self) -> SceneSnapshot {
        SceneSnapshot {
            background: self.background.clone(),
            base_background_layer: self.base_background_layer.clone(),
            background_layers: self.background_layers.clone(),
            foregrounds: self.foregrounds.clone(),
            framed_foregrounds: self.framed_foregrounds.clone(),
        }
    }

    pub(super) fn take_pending_scene(&mut self) -> SceneSnapshot {
        self.pending_scene_snapshot
            .take()
            .unwrap_or_else(|| self.scene_snapshot())
    }

    pub(super) fn finish_image_mutation(
        &mut self,
        scene: SceneSnapshot,
        transition_source: Option<SceneSnapshot>,
    ) {
        let mut visible = self.scene_snapshot();
        if let Some(source) = finish_scene_mutation(
            &mut visible,
            &mut self.pending_scene_snapshot,
            scene,
            transition_source.is_some(),
        ) {
            let now = get_time();
            prepare_pending_scene_for_presentation(&source, &mut visible, now);
            self.install_scene(visible);
            self.begin_image_transition(source, now);
        }
    }

    pub(super) fn install_scene(&mut self, scene: SceneSnapshot) {
        self.background = scene.background;
        self.base_background_layer = scene.base_background_layer;
        self.background_layers = scene.background_layers;
        self.reconcile_layer_videos();
        self.foregrounds = scene.foregrounds;
        self.framed_foregrounds = scene.framed_foregrounds;
        self.layer_animations.retain(|animation| {
            self.foregrounds
                .iter()
                .any(|layer| layer.id == animation.id)
        });
        self.background_layer_animations.retain(|animation| {
            self.background_layers
                .iter()
                .any(|layer| layer.id == animation.id)
        });
    }

    fn reconcile_layer_videos(&mut self) {
        let video_layers = self
            .base_background_layer
            .iter()
            .chain(&self.background_layers)
            .filter(|layer| layer.video)
            .map(|layer| {
                (
                    layer.id,
                    layer.file.clone(),
                    layer.path.clone(),
                    layer.video_looped,
                )
            })
            .collect::<Vec<_>>();
        self.layer_videos.retain(|id, playback| {
            video_layers.iter().any(|(layer_id, file, path, _)| {
                id == layer_id && &playback.file == file && &playback.path == path
            })
        });
        let stage = self.stage_size();
        let width = stage.x as u32;
        let height = stage.y as u32;
        for (id, file, path, looped) in video_layers {
            if self.layer_videos.contains_key(&id) {
                continue;
            }
            let Some(video_path) = resolve_layer_video_path(&self.assets, &file, &path) else {
                continue;
            };
            let alpha_path = layer_video_alpha_path(&video_path);
            let Some(decoder) = spawn_layer_video_decoder(
                &video_path,
                alpha_path.as_deref(),
                width,
                height,
                looped,
            ) else {
                self.status = "FFmpeg was not found; video layers are unavailable".to_owned();
                continue;
            };
            let texture = Texture2D::from_rgba8(
                width as u16,
                height as u16,
                &vec![0; width as usize * height as usize * 4],
            );
            texture.set_filter(FilterMode::Linear);
            self.layer_videos.insert(
                id,
                LayerVideoPlayback {
                    file,
                    path,
                    decoder,
                    texture,
                    received_frame: false,
                },
            );
        }
    }

    pub(super) fn begin_synchronous_background_transition(
        &mut self,
        source: SceneSnapshot,
        command: &Command,
        now: f64,
    ) -> bool {
        let default_milliseconds = self.assets.config().background_fade_milliseconds as f64;
        let default_vague = self.assets.config().transition_vague as f64;
        let duration = background_transition_duration(command, self.skip, default_milliseconds);
        let post_wait = background_transition_post_wait(command, self.skip);
        if duration == 0.0 {
            self.transition = None;
            self.wait = if post_wait > 0.0 {
                WaitState::Timed(now + post_wait)
            } else {
                WaitState::None
            };
            return self.wait != WaitState::None;
        }

        let kind = transition_rule_name(command)
            .and_then(|rule| self.resolve_image(&rule, ":rule/"))
            .map_or(TransitionKind::CrossFade, |texture| TransitionKind::Rule {
                texture,
            });
        self.transition = Some(TransitionEffect {
            started: now,
            source,
            kind,
            duration,
            vague: command.number("vague").unwrap_or(default_vague).max(0.0) as f32,
            input: TransitionInput::Enabled,
            post_wait,
            blocking: true,
        });
        self.wait = WaitState::Transition;
        true
    }

    pub(super) fn begin_image_transition(&mut self, source: SceneSnapshot, now: f64) {
        if self.skip {
            self.transition = None;
        } else {
            let config = self.assets.config();
            self.transition = Some(TransitionEffect {
                started: now,
                source,
                kind: TransitionKind::CrossFade,
                duration: milliseconds_to_seconds(config.foreground_transition_milliseconds as f64),
                vague: config.transition_vague.max(0) as f32,
                input: TransitionInput::Enabled,
                post_wait: 0.0,
                blocking: false,
            });
        }
    }

    pub(super) fn flush_pending_scene_for_wait(&mut self) {
        let now = get_time();
        let mut visible = self.scene_snapshot();
        let Some(source) =
            commit_pending_scene_for_wait(&mut visible, &mut self.pending_scene_snapshot, now)
        else {
            return;
        };
        self.install_scene(visible);
        self.begin_image_transition(source, now);
    }

    pub(super) fn start_transition(&mut self, command: &Command) -> bool {
        let now = get_time();
        let mut visible = self.scene_snapshot();
        let Some(source) =
            commit_pending_scene(&mut visible, &mut self.pending_scene_snapshot, now)
        else {
            return false;
        };
        self.install_scene(visible);

        let default_milliseconds = self.assets.config().foreground_transition_milliseconds as f64;
        let default_vague = self.assets.config().transition_vague as f64;
        let duration = transition_duration(
            command.number("time").or_else(|| command.number("fade")),
            default_milliseconds,
        );
        let input = transition_input(command.integer("input"));
        let immediate = command.integer("type") == Some(0)
            || duration == 0.0
            || (self.skip && input != TransitionInput::Disabled);
        if immediate {
            self.transition = None;
            let post_wait = if self.skip && input != TransitionInput::Disabled {
                0.0
            } else {
                milliseconds_to_seconds(command.number("wait").unwrap_or(0.0))
            };
            self.wait = if post_wait > 0.0 {
                WaitState::Timed(get_time() + post_wait)
            } else {
                WaitState::None
            };
            return self.wait != WaitState::None;
        }

        let kind = transition_rule_name(command)
            .and_then(|rule| self.resolve_image(&rule, ":rule/"))
            .map_or(TransitionKind::CrossFade, |texture| TransitionKind::Rule {
                texture,
            });
        self.transition = Some(TransitionEffect {
            started: now,
            source,
            kind,
            duration,
            vague: command.number("vague").unwrap_or(default_vague).max(0.0) as f32,
            input,
            post_wait: milliseconds_to_seconds(command.number("wait").unwrap_or(0.0)),
            blocking: true,
        });
        self.wait = WaitState::Transition;
        true
    }

    pub(super) fn finish_transition_wait(&mut self, now: f64, input_skipped: bool) {
        let post_wait = self
            .transition
            .take()
            .filter(|effect| effect.blocking)
            .map_or(0.0, |effect| {
                transition_post_wait(effect.post_wait, input_skipped)
            });
        self.wait = if post_wait > 0.0 {
            WaitState::Timed(now + post_wait)
        } else {
            WaitState::None
        };
    }

    pub(super) fn set_color_tone(&mut self, command: &Command) {
        self.color_tone = match command.string("mode").unwrap_or("reset") {
            "reset" | "anistop" => None,
            "gray" => Some(ColorTone::Gray),
            "nega" => Some(ColorTone::Negative),
            "sepia" => Some(ColorTone::Sepia(parse_hex_color(
                command.string("color").unwrap_or("c09060"),
            ))),
            "add" | "multi" => Some(ColorTone::Multiply(parse_hex_color(
                command.string("color").unwrap_or("ffffff"),
            ))),
            _ => {
                self.warn_unsupported(command);
                return;
            }
        };
    }

    pub(super) async fn confirm_choice(&mut self, choice: Choice) {
        self.choices.clear();
        self.focused_choice = None;
        self.choice_mouse_position = None;
        if self.external_map.take().is_some() {
            self.stop_bgm_faded(1_000.0);
        }
        self.wait = WaitState::None;
        let resolution = resolve_choice(&choice);
        if let Some(expression) = resolution.expression.as_deref()
            && !evaluate_flag_expression(&mut self.flags, expression)
        {
            self.status = format!("Unsupported choice expression: {expression}");
        }
        match resolution.destination {
            ChoiceDestination::Script { file, label } => {
                if let Err(error) = self.switch_script(&file, label.as_deref()).await {
                    self.status = format!("Failed to open choice destination: {error}");
                }
            }
            ChoiceDestination::Label(label) => self.jump_label(&label),
            ChoiceDestination::Number(number) => {
                self.flags.insert("f.s".to_owned(), number as f64);
            }
        }
    }

    pub(super) fn choice_caption(
        &self,
        choice_index: usize,
        label: Option<&str>,
        file: Option<&str>,
    ) -> String {
        if let Some(caption) = self
            .script
            .choices_for_block(self.position.block)
            .and_then(|choices| choices.get(choice_index))
        {
            return caption.clone();
        }
        if let Some(file) = file {
            return file.to_owned();
        }
        label
            .unwrap_or("選択肢")
            .trim_start_matches("select")
            .trim_start_matches("label")
            .to_owned()
    }

    pub(super) fn jump_label(&mut self, label: &str) {
        self.focused_choice = None;
        self.choice_mouse_position = None;
        if let Some(position) = self.script.labels.get(label).copied() {
            self.position = position;
        }
    }

    pub(super) async fn switch_script(&mut self, file: &str, label: Option<&str>) -> Result<()> {
        self.focused_choice = None;
        self.choice_mouse_position = None;
        self.external_map = None;
        self.external_link_button = None;
        self.key_skip_target = None;
        self.brand_logo = None;
        let name = normalize_script_name(&self.assets, file);
        self.script = load_script(&self.assets, &name)?;
        self.script_name = name;
        self.position = Position::default();
        if let Some(label) = label {
            self.jump_label(label);
        }
        self.schedule_current_script_preload();
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum SystemVoiceAction<'a> {
    Stop { milliseconds: f64 },
    Play { group: &'a str },
    None,
}

pub(super) fn system_voice_action(command: &Command, skipped: bool) -> SystemVoiceAction<'_> {
    if command.integer("stop") == Some(1) {
        let milliseconds = if skipped {
            0.0
        } else {
            command.number("time").unwrap_or(0.0).max(0.0)
        };
        SystemVoiceAction::Stop { milliseconds }
    } else if let Some(group) = command.string("file").or_else(|| command.string("0")) {
        SystemVoiceAction::Play { group }
    } else {
        SystemVoiceAction::None
    }
}

pub(super) fn key_skip_target(command: &Command) -> Option<KeySkipTarget> {
    Some(KeySkipTarget {
        key: command.string("key")?.to_owned(),
        file: command.string("file").map(str::to_owned),
        label: command.string("label").map(str::to_owned),
    })
}

fn key_skip_input_pressed(target: Option<&KeySkipTarget>) -> bool {
    let Some(target) = target else {
        return false;
    };
    match target.key.as_str() {
        "MWCLICK" => {
            is_mouse_button_pressed(MouseButton::Left)
                || is_mouse_button_pressed(MouseButton::Right)
                || is_key_pressed(KeyCode::Enter)
                || is_key_pressed(KeyCode::Escape)
                || is_key_pressed(KeyCode::Space)
        }
        _ => false,
    }
}

pub(super) fn external_link_button(command: &Command) -> Option<ExternalLinkButton> {
    let url = command.string("url")?.trim();
    let mut coordinates = command
        .string("clip")?
        .split(',')
        .map(|value| value.trim().parse::<f32>());
    let x = coordinates.next()?.ok()?;
    let y = coordinates.next()?.ok()?;
    let width = coordinates.next()?.ok()?;
    let height = coordinates.next()?.ok()?;
    if coordinates.next().is_some() || url.is_empty() || width <= 0.0 || height <= 0.0 {
        return None;
    }
    Some(ExternalLinkButton {
        rect: Rect::new(x, y, width, height),
        url: url.to_owned(),
    })
}

fn open_external_url(url: &str) -> Result<()> {
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = std::process::Command::new("explorer.exe");
        command.arg(url);
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = std::process::Command::new("open");
        command.arg(url);
        command
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(url);
        command
    };
    command.spawn().context("spawning the system URL handler")?;
    Ok(())
}

pub(super) fn image_command_is_synchronous(command: &Command) -> bool {
    command.integer("sync").unwrap_or(0) == 1
}

pub(super) fn milliseconds_to_seconds(milliseconds: f64) -> f64 {
    milliseconds.max(0.0) / 1000.0
}

pub(super) fn transition_duration(milliseconds: Option<f64>, default_milliseconds: f64) -> f64 {
    milliseconds_to_seconds(milliseconds.unwrap_or(default_milliseconds))
}

pub(super) fn transition_input(input: Option<i64>) -> TransitionInput {
    match input.unwrap_or(1) {
        0 => TransitionInput::Disabled,
        2 => TransitionInput::SkipAtStart,
        _ => TransitionInput::Enabled,
    }
}

pub(super) fn transition_rule_name(command: &Command) -> Option<String> {
    command
        .string("rule")
        .map(str::to_owned)
        .or_else(|| command.integer("rule").map(|rule| format!("{rule:03}")))
}

pub(super) fn transition_post_wait(post_wait: f64, input_skipped: bool) -> f64 {
    if input_skipped {
        0.0
    } else {
        post_wait.max(0.0)
    }
}

pub(super) fn transition_progress(started: f64, duration: f64, now: f64) -> f64 {
    if duration <= 0.0 {
        1.0
    } else {
        ((now - started) / duration).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
pub(super) fn rule_mask_alpha(rule: f32, progress: f32, vague: f32) -> f32 {
    let progress = progress.clamp(0.0, 1.0);
    if progress <= 0.0 {
        return 0.0;
    }
    if progress >= 1.0 {
        return 1.0;
    }
    let rule = rule.clamp(0.0, 1.0) * 255.0;
    let threshold = progress * (255.0 + vague.max(0.0));
    if vague <= 0.0 {
        f32::from(rule <= threshold)
    } else {
        ((threshold - rule) / vague).clamp(0.0, 1.0)
    }
}

pub(super) fn background_command_is_synchronous(command: &Command) -> bool {
    command
        .integer("sync")
        .unwrap_or_else(|| i64::from(command.integer("id").is_none()))
        == 1
}

pub(super) fn background_transition_duration(
    command: &Command,
    skipped: bool,
    default_milliseconds: f64,
) -> f64 {
    let milliseconds = command.number("time").unwrap_or(default_milliseconds);
    if skipped || command.integer("notrans") == Some(1) || milliseconds < 2.0 {
        0.0
    } else {
        milliseconds_to_seconds(milliseconds)
    }
}

pub(super) fn background_transition_post_wait(command: &Command, skipped: bool) -> f64 {
    if skipped {
        0.0
    } else {
        milliseconds_to_seconds(command.number("wait").unwrap_or(0.0))
    }
}

pub(super) fn foreground_changes_scene_composition(
    scene: &SceneSnapshot,
    command: &Command,
) -> bool {
    let mut foregrounds = scene.foregrounds.clone();
    foregrounds.extend(
        scene
            .framed_foregrounds
            .iter()
            .filter_map(|frame| frame.foreground.clone()),
    );
    foreground_changes_composition(&foregrounds, command)
}

pub(super) fn finish_scene_mutation(
    visible: &mut SceneSnapshot,
    pending: &mut Option<SceneSnapshot>,
    destination: SceneSnapshot,
    synchronous: bool,
) -> Option<SceneSnapshot> {
    if synchronous {
        let source = std::mem::replace(visible, destination);
        Some(source)
    } else {
        *pending = Some(destination);
        None
    }
}

pub(super) fn commit_pending_scene(
    visible: &mut SceneSnapshot,
    pending: &mut Option<SceneSnapshot>,
    now: f64,
) -> Option<SceneSnapshot> {
    let mut destination = pending.take()?;
    prepare_pending_scene_for_presentation(visible, &mut destination, now);
    Some(std::mem::replace(visible, destination))
}

pub(super) fn commit_pending_scene_for_wait(
    visible: &mut SceneSnapshot,
    pending: &mut Option<SceneSnapshot>,
    now: f64,
) -> Option<SceneSnapshot> {
    commit_pending_scene(visible, pending, now)
}

pub(super) fn prepare_pending_scene_for_presentation(
    visible: &SceneSnapshot,
    pending: &mut SceneSnapshot,
    now: f64,
) {
    if let Some(layer) = &mut pending.base_background_layer
        && visible.base_background_layer.as_ref() != Some(layer)
    {
        activate_image_tweens(layer, now);
        if !layer.animation_frames.is_empty() {
            layer.animation_started = now;
        }
    }
    for layer in &mut pending.background_layers {
        if !visible.background_layers.iter().any(|old| old == layer) {
            activate_image_tweens(layer, now);
            if !layer.animation_frames.is_empty() {
                layer.animation_started = now;
            }
        }
    }
    for frame in &mut pending.framed_foregrounds {
        if !visible.framed_foregrounds.iter().any(|old| old == frame) {
            frame.started = now;
        }
    }
}

pub(super) fn scene_unlock_name(command: &Command) -> Result<Option<&str>, ()> {
    match command.string("mode").unwrap_or("end") {
        "end" => Ok(command.string("file").or_else(|| command.string("0"))),
        "start" | "del" => Ok(None),
        _ => Err(()),
    }
}

pub(super) fn foreground_animation_defaults(action: &str) -> Option<(f64, f64)> {
    match action {
        "びっくり" => Some((120.0, 15.0)),
        "ジャンプ" => Some((300.0, 20.0)),
        // Native `image_act` animates layer zoom from 100% to this percentage
        // and back. `size` is therefore a percentage for this action only.
        "ドッキリ" => Some((80.0, 110.0)),
        "あくび" => Some((800.0, 12.0)),
        "おじぎ" => Some((600.0, 20.0)),
        "うなづく" => Some((120.0, 10.0)),
        "うんうん" => Some((100.0, 12.0)),
        "いいえ" => Some((120.0, 12.0)),
        "ゆらゆら" => Some((400.0, 4.0)),
        "縦揺れ" => Some((50.0, 8.0)),
        // Native scripts may spell simple motion paths as direction initials.
        // Their time argument is the duration of one leg, like the named paths.
        "ud" => Some((120.0, 10.0)),
        "rlr" => Some((120.0, 12.0)),
        "浮遊" => Some((120.0, 10.0)),
        "振動下" | "振動右" => Some((400.0, 10.0)),
        "振動" => Some((400.0, 10.0)),
        "浮遊横" => Some((100.0, 10.0)),
        "quake" => Some((450.0, 8.0)),
        _ => None,
    }
}

pub(super) fn apply_delayed_message_portrait(
    active_portrait: &mut Option<MessagePortrait>,
    portrait_candidates: &mut HashMap<String, MessagePortrait>,
    command: &Command,
) {
    if command.name != "fg" || command.integer("mode") != Some(1) {
        return;
    }
    let character = command.string("ch");
    let mut ignored_stage = Vec::new();
    apply_foreground_to(&mut ignored_stage, portrait_candidates, command);
    refresh_active_message_portrait(active_portrait, portrait_candidates, character);
}

fn refresh_active_message_portrait(
    active_portrait: &mut Option<MessagePortrait>,
    portrait_candidates: &HashMap<String, MessagePortrait>,
    character: Option<&str>,
) {
    let Some(character) = character else {
        return;
    };
    if active_portrait
        .as_ref()
        .is_some_and(|portrait| portrait.character == character)
        && let Some(replacement) = portrait_candidates.get(character)
    {
        *active_portrait = Some(replacement.clone());
    }
}

pub(super) fn foreground_animation_duration(action: &str, segment_time: f64) -> f64 {
    let multiplier = match action {
        "びっくり" | "ジャンプ" | "ドッキリ" | "ud" | "振動下" | "振動右" => 2.0,
        "あくび" | "浮遊" => 4.0,
        "おじぎ" => 2.5,
        "うなづく" => 2.0,
        "うんうん" => 4.0,
        "いいえ" | "ゆらゆら" | "rlr" => 4.0,
        "縦揺れ" => 9.0,
        _ => 1.0,
    };
    segment_time * multiplier
}
