use super::*;

impl Engine {
    pub(super) async fn handle_hotkeys(&mut self) -> Result<()> {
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
                self.stop_all_effects();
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
        let mouse = mouse_stage_position();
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
        if let Some(playback) = &self.bgm
            && let Some(sound) = self.sounds.get(&playback.active_key)
        {
            set_sound_volume(sound, playback.volume * self.settings.bgm_volume);
        }
        if let Some(key) = &self.voice
            && let Some(sound) = self.sounds.get(key)
        {
            set_sound_volume(sound, 0.85 * self.settings.voice_volume);
        }
        for key in self.loop_voices.values() {
            if let Some(sound) = self.sounds.get(key) {
                set_sound_volume(sound, self.settings.voice_volume);
            }
        }
        for key in self.effects.values() {
            if let Some(sound) = self.sounds.get(key) {
                set_sound_volume(sound, self.settings.se_volume);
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
        if let Some(voice_ends_at) = self.voice_ends_at {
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
        if let WaitState::Timed(deadline) = self.wait {
            return self.skip || get_time() >= deadline;
        }
        let clicked = is_key_pressed(KeyCode::Space)
            || is_key_pressed(KeyCode::Enter)
            || is_mouse_button_pressed(MouseButton::Left);
        if clicked && !self.message_fully_visible() {
            self.message_started = f64::NEG_INFINITY;
            return false;
        }
        clicked || self.skip || (self.auto && self.auto_dialogue_ready())
    }

    pub(super) async fn advance(&mut self) -> Result<()> {
        self.stop_voice();
        self.voice_ends_at = None;
        self.wait = WaitState::None;
        self.dialogue = None;
        self.active_portrait = None;
        self.pending_scene_snapshot = (!self.skip).then(|| self.scene_snapshot());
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
                self.message_visible = true;
                let language = self
                    .script
                    .blocks
                    .get(self.position.block)
                    .and_then(|block| block.language_key.as_deref());
                self.dialogue = self.script.dialogue_for_key(language).cloned();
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
                self.voice_ends_at = None;
                if !self.skip
                    && let Some(line) = &self.dialogue
                {
                    let voice_file = line.voice_file.clone();
                    let voice_character = line.voice_character.clone();
                    if let Some(file) = voice_file {
                        self.play_voice(&file, voice_character.as_deref()).await;
                    }
                }
                self.wait = WaitState::Dialogue;
                self.auto_started = get_time();
                return Ok(true);
            }
            "bg" => {
                if let Some(file) = command.string("file") {
                    let path = command.string("path").unwrap_or(":bg/");
                    let image = self.resolve_image(file, path);
                    let animation = image
                        .is_none()
                        .then(|| self.resolve_image_animation(file, path))
                        .flatten();
                    if image.is_none() && animation.is_none() {
                        // A missing asset must not erase the currently displayed scene.
                        // Doing so exposes the black clear colour and makes the rest of
                        // the scene look blank.
                        self.status = format!("Background asset not found: {path}{file}");
                        self.warn_unsupported(&command);
                    } else if let Some(mut layer) = background_layer_from_command(&command) {
                        if let Some(animation) = animation {
                            layer.animation_frames = animation.frames;
                            layer.animation_frame_seconds = animation.frame_seconds;
                            layer.animation_started = get_time();
                        }
                        self.begin_image_transition();
                        apply_background_layer_to(&mut self.background_layers, layer);
                    } else if let Some(background) = image
                        && self.background.as_deref() != Some(&background)
                    {
                        self.begin_image_transition();
                        self.background = Some(background);
                        self.background_layers.clear();
                        self.foregrounds.clear();
                        self.framed_foregrounds.clear();
                    } else if animation.is_some() {
                        self.status =
                            format!("Animated background requires a layer id: {path}{file}");
                        self.warn_unsupported(&command);
                    }
                }
            }
            "fg" => {
                if foreground_changes_composition(&self.foregrounds, &command) {
                    self.begin_image_transition();
                }
                self.apply_foreground(&command);
                if let Some(character) = command.string("ch") {
                    attach_foreground_to_frame(
                        &mut self.framed_foregrounds,
                        &mut self.foregrounds,
                        character,
                    );
                }
            }
            "fgf" => {
                self.begin_image_transition();
                if !apply_framed_foreground_to(
                    &mut self.framed_foregrounds,
                    &mut self.foregrounds,
                    &command,
                    get_time(),
                ) && command.integer("mode") != Some(-1)
                {
                    self.warn_unsupported(&command);
                }
            }
            "fgact" => self.start_foreground_animation(&command),
            "quake" => self.start_quake(&command),
            "flash" => self.start_flash(&command),
            "extrans" => self.start_transition(&command),
            "colortone" => self.set_color_tone(&command),
            "movie" => {
                if let Some(file) = command.string("file") {
                    self.play_movie(file).await;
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
                let milliseconds = command.number("time").unwrap_or(0.0).max(0.0);
                if !self.skip && milliseconds > 0.0 {
                    self.wait = WaitState::Timed(get_time() + milliseconds / 1000.0);
                    return Ok(true);
                }
            }
            "eval" => {
                if let Some(expression) = command.string("exp")
                    && !evaluate_flag_expression(&mut self.flags, expression)
                {
                    self.warn_unsupported(&command);
                }
            }
            "sceneend" => {
                if let Some(scene) = command.string("file").or_else(|| command.string("0")) {
                    self.unlocked_scenes.insert(scene.to_owned());
                }
            }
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
            // These commands clear caches or optional notification/message UI
            // that this runtime does not retain, so their native equivalent is a no-op.
            "ntclear" | "cacheclear" => {}
            "line" if command.string("mode") == Some("del") => {}
            "cgdel" => {
                self.begin_image_transition();
                if command.integer("id").unwrap_or(-1) < 0 {
                    self.background_layers.clear();
                } else if let Some(id) = command.integer("id") {
                    self.background_layers.retain(|layer| layer.id != id);
                }
            }
            "bgm" => {
                if command.integer("stop") == Some(1) {
                    self.stop_bgm();
                } else if let Some(file) = command.string("file") {
                    let looped = command.integer("loop") != Some(0);
                    let volume = command
                        .number("vol")
                        .map(|value| (value as f32 / 100.0).clamp(0.0, 1.0))
                        .unwrap_or(0.55);
                    self.play_bgm(file, looped, volume).await;
                }
            }
            "se" => {
                let id = command.integer("id").unwrap_or(1);
                if command.integer("stop") == Some(1) {
                    if id < 0 {
                        self.stop_all_effects();
                    } else {
                        self.stop_effect(id);
                    }
                } else if !self.skip
                    && let Some(file) = command.string("file")
                {
                    let looped = command.integer("loop") == Some(1);
                    let volume = command
                        .number("vol")
                        .map(|value| (value as f32 / 100.0).clamp(0.0, 1.0))
                        .unwrap_or(0.7);
                    self.play_effect(id, file, looped, volume).await;
                }
            }
            "lvo" => {
                let character = command.string("ch");
                if command.integer("stop") == Some(1) {
                    self.stop_loop_voice(character);
                } else if let Some(file) = command.string("file") {
                    let looped = command.integer("loop") != Some(0);
                    let volume = command
                        .number("vol")
                        .map(|value| (value as f32 / 100.0).clamp(0.0, 1.0))
                        .unwrap_or(0.7);
                    self.play_loop_voice(file, character, looped, volume).await;
                }
            }
            "vostop" => self.stop_voice(),
            "select" => {
                if command.string("text") == Some("select") {
                    let label = command.string("label").map(str::to_owned);
                    let file = command.string("file").map(str::to_owned);
                    let choice_index = self.pending_choices.len();
                    let caption =
                        self.choice_caption(choice_index, label.as_deref(), file.as_deref());
                    self.pending_choices.push(Choice {
                        text: caption,
                        target_file: file,
                        target_label: label,
                        expression: command.string("exp").map(str::to_owned),
                        condition: command.string("cond").map(str::to_owned),
                        number: choice_index + 1,
                    });
                } else if !self.pending_choices.is_empty() {
                    self.choices = std::mem::take(&mut self.pending_choices)
                        .into_iter()
                        .filter(|choice| {
                            choice.condition.as_deref().is_none_or(|condition| {
                                evaluate_flag_condition(&self.flags, condition)
                            })
                        })
                        .collect();
                    if !self.choices.is_empty() {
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
            "return" | "title" => {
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
                "[WARN] unsupported runtime feature: script={:?} block={} command={}: {}",
                self.script_name,
                self.position.block + 1,
                self.position.command,
                warning.message
            );
        }
    }

    pub(super) fn apply_foreground(&mut self, command: &Command) {
        apply_foreground_to(
            &mut self.foregrounds,
            &mut self.portrait_candidates,
            command,
        );
        self.layer_animations.retain(|animation| {
            self.foregrounds
                .iter()
                .any(|layer| layer.id == animation.id)
        });
    }

    pub(super) fn start_foreground_animation(&mut self, command: &Command) {
        let id = command.integer("id").unwrap_or(20);
        if !self.foregrounds.iter().any(|layer| layer.id == id) {
            return;
        }
        let action = command.string("act").unwrap_or("quake");
        if matches!(action, "停止" | "stopact") {
            self.layer_animations.retain(|animation| animation.id != id);
            return;
        }
        let Some((default_time, default_size)) = foreground_animation_defaults(action) else {
            self.warn_unsupported(command);
            return;
        };
        let segment_time = command.number("time").unwrap_or(default_time).max(1.0);
        let duration = foreground_animation_duration(action, segment_time) / 1000.0;
        self.layer_animations.retain(|animation| animation.id != id);
        self.layer_animations.push(LayerAnimation {
            id,
            action: action.to_owned(),
            started: get_time(),
            duration,
            size: command.number("size").unwrap_or(default_size) as f32,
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
            background_layers: self.background_layers.clone(),
            foregrounds: self.foregrounds.clone(),
            framed_foregrounds: self.framed_foregrounds.clone(),
        }
    }

    pub(super) fn begin_image_transition(&mut self) {
        if self.skip {
            self.transition = None;
            self.pending_scene_snapshot = None;
        } else if let Some(source) = self.pending_scene_snapshot.take() {
            self.transition = Some(TransitionEffect {
                started: get_time(),
                source,
            });
        }
    }

    pub(super) fn start_transition(&mut self, _command: &Command) {
        if self.skip {
            self.transition = None;
        }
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

    pub(super) fn choice_caption(
        &self,
        choice_index: usize,
        label: Option<&str>,
        file: Option<&str>,
    ) -> String {
        let language = self
            .script
            .blocks
            .get(self.position.block)
            .and_then(|block| block.language_key.as_deref());
        if let Some(caption) = self
            .script
            .choices_for_key(language)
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
        if let Some(position) = self.script.labels.get(label).copied() {
            self.position = position;
        }
    }

    pub(super) async fn switch_script(&mut self, file: &str, label: Option<&str>) -> Result<()> {
        let name = normalize_script_name(file);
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

pub(super) fn foreground_animation_defaults(action: &str) -> Option<(f64, f64)> {
    match action {
        "びっくり" => Some((120.0, 15.0)),
        "ジャンプ" => Some((300.0, 20.0)),
        "おじぎ" => Some((600.0, 20.0)),
        "うなづく" => Some((120.0, 10.0)),
        "うんうん" => Some((100.0, 12.0)),
        "いいえ" => Some((120.0, 12.0)),
        "縦揺れ" => Some((50.0, 8.0)),
        "quake" => Some((450.0, 8.0)),
        _ => None,
    }
}

pub(super) fn foreground_animation_duration(action: &str, segment_time: f64) -> f64 {
    let multiplier = match action {
        "びっくり" | "ジャンプ" => 2.0,
        "おじぎ" => 2.5,
        "うなづく" => 2.0,
        "うんうん" => 4.0,
        "いいえ" => 4.0,
        "縦揺れ" => 9.0,
        _ => 1.0,
    };
    segment_time * multiplier
}
