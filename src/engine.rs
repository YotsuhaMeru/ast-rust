mod audio;
mod media;

use self::{
    audio::{ogg_duration, prepare_sound_for_quad_snd},
    media::{
        MOVIE_FRAME_BYTES, movie_finished, resolve_movie_key, spawn_movie_audio,
        spawn_movie_decoder, staff_image_parts, staff_roll_duration, staff_roll_spec,
    },
};
use crate::{
    assets::AssetSource,
    ast::{Command, Dialogue, Position, Script},
};
use anyhow::{Context, Result};
use macroquad::{
    audio::{PlaySoundParams, Sound, load_sound_from_bytes, play_sound, stop_sound},
    prelude::*,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender, TryRecvError},
    thread,
};

const STAGE_W: f32 = 1280.0;
const STAGE_H: f32 = 720.0;
const IMAGE_TRANSITION_SECONDS: f64 = 0.5;
const MAX_PRELOAD_WORKERS: usize = 4;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SaveData {
    script: String,
    block: usize,
    background: Option<String>,
    foregrounds: Vec<(i64, String, Option<String>)>,
}

#[derive(Debug, Clone)]
struct Layer {
    id: i64,
    character: Option<String>,
    file: String,
    face: Option<String>,
    path: String,
    x: f32,
    y: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MessagePortrait {
    character: String,
    file: String,
    face: Option<String>,
    path: String,
}

#[derive(Debug, Clone)]
struct LayerAnimation {
    id: i64,
    action: String,
    started: f64,
    duration: f64,
    size: f32,
}

#[derive(Debug, Clone, Copy)]
struct QuakeEffect {
    started: f64,
    duration: f64,
    width: f32,
    height: f32,
}

#[derive(Debug, Clone, Copy)]
struct FlashEffect {
    started: f64,
    duration: f64,
    color: Color,
    alpha: f32,
    loops: u32,
}

#[derive(Debug, Clone)]
struct SceneSnapshot {
    background: Option<String>,
    foregrounds: Vec<Layer>,
}

#[derive(Debug, Clone)]
struct TransitionEffect {
    started: f64,
    source: SceneSnapshot,
}

#[derive(Debug, Clone)]
enum ColorTone {
    Gray,
    Sepia(Color),
    Negative,
    Multiply(Color),
}

#[derive(Debug, Clone)]
struct Choice {
    text: String,
    target_file: Option<String>,
    target_label: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum WaitState {
    None,
    Dialogue,
    Timed(f64),
    Choice,
    End,
}

#[derive(Debug, Clone)]
struct BgmPlayback {
    active_key: String,
    continuation: Option<String>,
    continue_at: Option<f64>,
    loop_continuation: bool,
    volume: f32,
}

#[derive(Debug)]
enum PreloadItem {
    Image(String),
    Sound(String),
}

enum PreparedAsset {
    Image {
        key: String,
        width: u16,
        height: u16,
        rgba: Vec<u8>,
        position: Option<(f32, f32)>,
    },
    Sound {
        key: String,
        bytes: Vec<u8>,
    },
}

struct PreloadResult {
    generation: u64,
    asset: Result<PreparedAsset>,
}

pub struct Engine {
    assets: AssetSource,
    script_name: String,
    script: Script,
    position: Position,
    textures: HashMap<String, Texture2D>,
    image_positions: HashMap<String, Option<Vec2>>,
    sounds: HashMap<String, Sound>,
    preload_queue: VecDeque<PreloadItem>,
    preload_sender: Sender<PreloadResult>,
    preload_receiver: Receiver<PreloadResult>,
    preload_generation: u64,
    preload_active: usize,
    preload_workers: usize,
    preload_total: usize,
    unsupported_warnings: HashSet<String>,
    background: Option<String>,
    foregrounds: Vec<Layer>,
    portrait_candidates: HashMap<String, MessagePortrait>,
    active_portrait: Option<MessagePortrait>,
    layer_animations: Vec<LayerAnimation>,
    quake: Option<QuakeEffect>,
    flash: Option<FlashEffect>,
    transition: Option<TransitionEffect>,
    pending_scene_snapshot: Option<SceneSnapshot>,
    color_tone: Option<ColorTone>,
    flags: HashMap<String, f64>,
    save_title: String,
    dialogue: Option<Dialogue>,
    choices: Vec<Choice>,
    pending_choices: Vec<Choice>,
    wait: WaitState,
    bgm: Option<BgmPlayback>,
    voice: Option<String>,
    loop_voices: HashMap<String, String>,
    effects: HashMap<i64, String>,
    auto: bool,
    skip: bool,
    auto_started: f64,
    message_visible: bool,
    status: String,
}

impl Engine {
    pub fn load(assets: AssetSource, script_name: &str) -> Result<Self> {
        let script_name = normalize_script_name(script_name);
        let script = load_script(&assets, &script_name)?;
        let (preload_sender, preload_receiver) = mpsc::channel();
        let preload_workers = thread::available_parallelism()
            .map_or(1, usize::from)
            .min(MAX_PRELOAD_WORKERS);
        Ok(Self {
            assets,
            script_name,
            script,
            position: Position::default(),
            textures: HashMap::new(),
            image_positions: HashMap::new(),
            sounds: HashMap::new(),
            preload_queue: VecDeque::new(),
            preload_sender,
            preload_receiver,
            preload_generation: 0,
            preload_active: 0,
            preload_workers,
            preload_total: 0,
            unsupported_warnings: HashSet::new(),
            background: None,
            foregrounds: Vec::new(),
            portrait_candidates: HashMap::new(),
            active_portrait: None,
            layer_animations: Vec::new(),
            quake: None,
            flash: None,
            transition: None,
            pending_scene_snapshot: None,
            color_tone: None,
            flags: HashMap::new(),
            save_title: String::new(),
            dialogue: None,
            choices: Vec::new(),
            pending_choices: Vec::new(),
            wait: WaitState::None,
            bgm: None,
            voice: None,
            loop_voices: HashMap::new(),
            effects: HashMap::new(),
            auto: false,
            skip: false,
            auto_started: get_time(),
            message_visible: true,
            status: String::new(),
        })
    }

    pub async fn run(mut self, font: Option<&Font>) -> Result<()> {
        self.schedule_current_script_preload();
        loop {
            let viewport = viewport();
            self.handle_hotkeys().await?;
            self.update_bgm();
            if self.should_advance() {
                self.advance().await?;
            }
            self.draw(viewport, font).await;
            next_frame().await;
            self.preload_next_asset().await;
        }
    }

    async fn handle_hotkeys(&mut self) -> Result<()> {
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

    fn should_advance(&self) -> bool {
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
        clicked || self.skip || (self.auto && get_time() - self.auto_started > 2.2)
    }

    async fn advance(&mut self) -> Result<()> {
        self.stop_voice();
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

    async fn execute(&mut self, command: Command) -> Result<bool> {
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
                    let background = self.resolve_image(file, path);
                    if background != self.background {
                        self.begin_image_transition();
                        self.background = background;
                    }
                }
            }
            "fg" => {
                if foreground_changes_composition(&self.foregrounds, &command) {
                    self.begin_image_transition();
                }
                self.apply_foreground(&command);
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
                    self.foregrounds.clear();
                } else if let Some(id) = command.integer("id") {
                    self.foregrounds.retain(|layer| layer.id != id);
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
                } else if let Some(file) = command.string("file") {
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
                    });
                } else if !self.pending_choices.is_empty() {
                    self.choices = std::mem::take(&mut self.pending_choices);
                    self.wait = WaitState::Choice;
                    return Ok(true);
                }
            }
            "excall" | "selback" => {
                if command.name == "excall"
                    && let Some(file) = command.string("file")
                {
                    self.switch_script(file, None).await?;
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

    fn warn_unsupported(&mut self, command: &Command) {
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

    fn apply_foreground(&mut self, command: &Command) {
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

    fn start_foreground_animation(&mut self, command: &Command) {
        let id = command.integer("id").unwrap_or(20);
        if !self.foregrounds.iter().any(|layer| layer.id == id) {
            return;
        }
        let action = command.string("act").unwrap_or("quake");
        let default_time = match action {
            "びっくり" | "うなづく" | "いいえ" => 120.0,
            "うんうん" => 400.0,
            "ジャンプ" => 300.0,
            "おじぎ" => 1_800.0,
            "quake" | "縦揺れ" => 450.0,
            _ => {
                self.warn_unsupported(command);
                return;
            }
        };
        let default_size = match action {
            "びっくり" => 15.0,
            "ジャンプ" | "おじぎ" => 20.0,
            "うなづく" => 10.0,
            "うんうん" | "いいえ" => 12.0,
            _ => 8.0,
        };
        let duration = command.number("time").unwrap_or(default_time).max(1.0) / 1000.0;
        self.layer_animations.retain(|animation| animation.id != id);
        self.layer_animations.push(LayerAnimation {
            id,
            action: action.to_owned(),
            started: get_time(),
            duration,
            size: command.number("size").unwrap_or(default_size) as f32,
        });
    }

    fn start_quake(&mut self, command: &Command) {
        if command.integer("stop") == Some(1) {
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

    fn start_flash(&mut self, command: &Command) {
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

    fn scene_snapshot(&self) -> SceneSnapshot {
        SceneSnapshot {
            background: self.background.clone(),
            foregrounds: self.foregrounds.clone(),
        }
    }

    fn begin_image_transition(&mut self) {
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

    fn start_transition(&mut self, _command: &Command) {
        if self.skip {
            self.transition = None;
        }
    }

    fn set_color_tone(&mut self, command: &Command) {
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

    fn choice_caption(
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

    fn jump_label(&mut self, label: &str) {
        if let Some(position) = self.script.labels.get(label).copied() {
            self.position = position;
        }
    }

    async fn switch_script(&mut self, file: &str, label: Option<&str>) -> Result<()> {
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

    fn schedule_current_script_preload(&mut self) {
        self.preload_generation = self.preload_generation.wrapping_add(1);
        let preload = script_preload_assets(&self.assets, &self.script);
        let mut retained_images = preload.images.iter().cloned().collect::<HashSet<_>>();
        self.collect_visible_image_keys(&mut retained_images);
        let mut retained_sounds = preload.sounds.iter().cloned().collect::<HashSet<_>>();
        self.collect_playing_sound_keys(&mut retained_sounds);

        self.textures.retain(|key, _| retained_images.contains(key));
        self.image_positions
            .retain(|key, _| retained_images.contains(key));
        self.sounds.retain(|key, _| retained_sounds.contains(key));

        self.preload_queue.clear();
        self.preload_queue.extend(
            preload
                .images
                .into_iter()
                .filter(|key| !self.textures.contains_key(key))
                .map(PreloadItem::Image),
        );
        self.preload_queue.extend(
            preload
                .sounds
                .into_iter()
                .filter(|key| !self.sounds.contains_key(key))
                .map(PreloadItem::Sound),
        );
        self.preload_total = self.preload_queue.len();
    }

    fn collect_visible_image_keys(&self, keys: &mut HashSet<String>) {
        if let Some(background) = &self.background {
            keys.insert(background.clone());
        }
        for layer in &self.foregrounds {
            self.collect_layer_image_keys(layer, keys);
        }
        if let Some(portrait) = &self.active_portrait {
            self.collect_portrait_image_keys(portrait, keys);
        }
        if let Some(transition) = &self.transition {
            if let Some(background) = &transition.source.background {
                keys.insert(background.clone());
            }
            for layer in &transition.source.foregrounds {
                self.collect_layer_image_keys(layer, keys);
            }
        }
    }

    fn collect_layer_image_keys(&self, layer: &Layer, keys: &mut HashSet<String>) {
        if let Some(key) = self.resolve_image(&layer.file, &layer.path) {
            keys.insert(key);
        }
        if let Some(face) = &layer.face
            && let Some(key) = self.resolve_image(face, &layer.path)
        {
            keys.insert(key);
        }
    }

    fn collect_portrait_image_keys(&self, portrait: &MessagePortrait, keys: &mut HashSet<String>) {
        if let Some(key) = self.resolve_image(&portrait.file, &portrait.path) {
            keys.insert(key);
        }
        if let Some(face) = &portrait.face
            && let Some(key) = self.resolve_image(face, &portrait.path)
        {
            keys.insert(key);
        }
    }

    fn collect_playing_sound_keys(&self, keys: &mut HashSet<String>) {
        if let Some(bgm) = &self.bgm {
            keys.insert(bgm.active_key.clone());
            if let Some(continuation) = &bgm.continuation {
                keys.insert(continuation.clone());
            }
        }
        if let Some(voice) = &self.voice {
            keys.insert(voice.clone());
        }
        keys.extend(self.loop_voices.values().cloned());
        keys.extend(self.effects.values().cloned());
    }

    async fn preload_next_asset(&mut self) {
        while let Ok(result) = self.preload_receiver.try_recv() {
            self.preload_active = self.preload_active.saturating_sub(1);
            if result.generation != self.preload_generation {
                continue;
            }
            let Ok(asset) = result.asset else {
                continue;
            };
            match asset {
                PreparedAsset::Image {
                    key,
                    width,
                    height,
                    rgba,
                    position,
                } => self.insert_prepared_texture(key, width, height, &rgba, position),
                PreparedAsset::Sound { key, bytes } => {
                    self.insert_prepared_sound(key, &bytes).await
                }
            }
            // GPU uploads and audio registration remain on the main thread. Limit
            // them to one per frame so completed workers cannot cause a frame spike.
            break;
        }

        while self.preload_active < self.preload_workers {
            let Some(item) = self.preload_queue.pop_front() else {
                break;
            };
            let key = match &item {
                PreloadItem::Image(key) | PreloadItem::Sound(key) => key,
            };
            let Ok(job) = self.assets.read_job(key) else {
                continue;
            };
            let sender = self.preload_sender.clone();
            let generation = self.preload_generation;
            self.preload_active += 1;
            thread::spawn(move || {
                let asset = job
                    .read()
                    .and_then(|bytes| prepare_preload_asset(item, bytes));
                let _ = sender.send(PreloadResult { generation, asset });
            });
        }
    }

    async fn play_movie(&mut self, file: &str) {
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

    async fn play_staff_roll(&mut self, character: &str) {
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

    async fn draw_staff_parts(&mut self, keys: &[String], origin_y: f32) {
        for (index, key) in keys.iter().enumerate() {
            if let Some(texture) = self.texture(key).await {
                draw_texture(&texture, 0.0, origin_y + index as f32 * 4096.0, WHITE);
            }
        }
    }

    async fn play_bgm(&mut self, file: &str, looped: bool, volume: f32) {
        self.stop_bgm();

        let single = format!("sound/bgm/{file}.ogg");
        if self.assets.contains(&single) {
            if let Some(key) = self.load_first_sound(std::slice::from_ref(&single)).await
                && let Some(sound) = self.sounds.get(&key)
            {
                play_sound(sound, PlaySoundParams { looped, volume });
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
                    volume,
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

    fn update_bgm(&mut self) {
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
            play_sound(sound, PlaySoundParams { looped, volume });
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

    async fn play_voice(&mut self, file: &str, character: Option<&str>) {
        self.stop_voice();
        let mut candidates = Vec::new();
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
                    looped: false,
                    volume: 0.85,
                },
            );
            self.voice = Some(key);
        }
    }

    async fn play_loop_voice(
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
            play_sound(sound, PlaySoundParams { looped, volume });
            self.loop_voices
                .insert(character.unwrap_or_default().to_owned(), key);
        }
    }

    async fn play_effect(&mut self, id: i64, file: &str, looped: bool, volume: f32) {
        self.stop_effect(id);
        let candidates = [
            format!("sound/se/{file}.ogg"),
            format!("sound/bgv/{file}.ogg"),
        ];
        if let Some(key) = self.load_first_sound(&candidates).await
            && let Some(sound) = self.sounds.get(&key)
        {
            play_sound(sound, PlaySoundParams { looped, volume });
            self.effects.insert(id, key);
        }
    }

    async fn insert_prepared_sound(&mut self, key: String, bytes: &[u8]) {
        if self.sounds.contains_key(&key) {
            return;
        }
        if let Ok(sound) = load_sound_from_bytes(bytes).await {
            self.sounds.insert(key, sound);
        }
    }

    async fn load_first_sound(&mut self, candidates: &[String]) -> Option<String> {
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

    fn stop_bgm(&mut self) {
        if let Some(playback) = self.bgm.take()
            && let Some(sound) = self.sounds.get(&playback.active_key)
        {
            stop_sound(sound);
        }
    }

    fn stop_voice(&mut self) {
        if let Some(key) = self.voice.take()
            && let Some(sound) = self.sounds.get(&key)
        {
            stop_sound(sound);
        }
    }

    fn stop_loop_voice(&mut self, character: Option<&str>) {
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

    fn stop_effect(&mut self, id: i64) {
        if let Some(key) = self.effects.remove(&id)
            && let Some(sound) = self.sounds.get(&key)
        {
            stop_sound(sound);
        }
    }

    fn stop_all_effects(&mut self) {
        let keys = self.effects.drain().map(|(_, key)| key).collect::<Vec<_>>();
        for key in keys {
            if let Some(sound) = self.sounds.get(&key) {
                stop_sound(sound);
            }
        }
    }

    fn stop_all_audio(&mut self) {
        self.stop_voice();
        self.stop_loop_voice(None);
        self.stop_all_effects();
        self.stop_bgm();
    }

    fn resolve_image(&self, file: &str, tag_path: &str) -> Option<String> {
        let base = image_base_path(tag_path);
        let candidates = [format!("{base}/{file}.png"), format!("image/{file}.png")];
        candidates
            .into_iter()
            .find(|candidate| self.assets.contains(candidate))
    }

    fn preload_texture(&mut self, key: &str) {
        if self.textures.contains_key(key) {
            return;
        }
        let Ok(bytes) = self.assets.read(key) else {
            return;
        };
        self.insert_texture(key.to_owned(), &bytes);
    }

    fn insert_texture(&mut self, key: String, bytes: &[u8]) {
        if self.textures.contains_key(&key) {
            return;
        }
        self.image_positions
            .entry(key.clone())
            .or_insert_with(|| png_position(bytes));
        let texture = Texture2D::from_file_with_format(bytes, None);
        texture.set_filter(FilterMode::Linear);
        self.textures.insert(key, texture);
    }

    fn insert_prepared_texture(
        &mut self,
        key: String,
        width: u16,
        height: u16,
        rgba: &[u8],
        position: Option<(f32, f32)>,
    ) {
        if self.textures.contains_key(&key) {
            return;
        }
        self.image_positions
            .insert(key.clone(), position.map(|(x, y)| vec2(x, y)));
        let texture = Texture2D::from_rgba8(width, height, rgba);
        texture.set_filter(FilterMode::Linear);
        self.textures.insert(key, texture);
    }

    async fn texture(&mut self, key: &str) -> Option<Texture2D> {
        self.preload_texture(key);
        self.textures.get(key).cloned()
    }

    fn image_position(&mut self, key: &str) -> Vec2 {
        if !self.image_positions.contains_key(key) {
            let position = self
                .assets
                .read(key)
                .ok()
                .and_then(|bytes| png_position(&bytes));
            self.image_positions.insert(key.to_owned(), position);
        }
        self.image_positions
            .get(key)
            .copied()
            .flatten()
            .unwrap_or(Vec2::ZERO)
    }

    async fn draw_scene(
        &mut self,
        background: Option<String>,
        layers: Vec<Layer>,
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
    }

    async fn draw(&mut self, view: Viewport, font: Option<&Font>) {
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
            self.draw_scene(source.background, source.foregrounds, now, 1.0)
                .await;
            self.draw_scene(
                self.background.clone(),
                self.foregrounds.clone(),
                now,
                progress,
            )
            .await;
        } else {
            self.transition = None;
            self.draw_scene(self.background.clone(), self.foregrounds.clone(), now, 1.0)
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
            draw_dialogue(line, font, has_portrait);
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
        set_default_camera();
        let _ = view;
    }

    async fn draw_message_portrait(&mut self, portrait: &MessagePortrait) {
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

    async fn draw_choices(&mut self, font: Option<&Font>) {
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

    fn save_path(&self) -> PathBuf {
        self.assets.save_path().to_path_buf()
    }

    fn save(&self) -> Result<()> {
        let data = SaveData {
            script: self.script_name.clone(),
            block: self.position.block,
            background: self.background.clone(),
            foregrounds: self
                .foregrounds
                .iter()
                .map(|layer| (layer.id, layer.file.clone(), layer.face.clone()))
                .collect(),
        };
        fs::write(self.save_path(), serde_json::to_vec_pretty(&data)?)?;
        Ok(())
    }

    async fn load_save(&mut self) -> Result<()> {
        let bytes = fs::read(self.save_path()).context("no Rust quick-save exists")?;
        self.stop_all_audio();
        let data: SaveData = serde_json::from_slice(&bytes)?;
        self.switch_script(&data.script, None).await?;
        self.position.block = data.block.min(self.script.blocks.len().saturating_sub(1));
        self.background = data.background;
        self.foregrounds = data
            .foregrounds
            .into_iter()
            .map(|(id, file, face)| Layer {
                id,
                character: None,
                file,
                face,
                path: ":fg/".to_owned(),
                x: 0.0,
                y: 0.0,
            })
            .collect();
        self.wait = WaitState::None;
        Ok(())
    }
}

fn foreground_changes_composition(foregrounds: &[Layer], command: &Command) -> bool {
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

fn apply_foreground_to(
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
        file: file.to_owned(),
        face: command.string("face").map(str::to_owned),
        path: command.string("path").unwrap_or(":fg/").to_owned(),
        x: command.number("x").unwrap_or(0.0) as f32,
        y: command.number("y").unwrap_or(0.0) as f32,
    };
    if let Some(existing) = foregrounds.iter_mut().find(|item| item.id == id) {
        *existing = layer;
    } else {
        foregrounds.push(layer);
        foregrounds.sort_by_key(|item| item.id);
    }
}

fn message_portrait_path(path: &str) -> String {
    path.replace(":fg", ":fa")
        .replace("/no/", "/fa/")
        .replace("/b1/", "/fa/")
        .replace("/b2/", "/fa/")
        .replace("/c1/", "/fa/")
        .replace("/c2/", "/fa/")
        .replace("/z1/", "/fa/")
        .replace("/z2/", "/fa/")
}

fn message_portrait_file(file: &str) -> String {
    for marker in ["_b1", "_b2", "_c1", "_c2", "_z1", "_z2"] {
        if let Some(index) = file.find(marker) {
            let mut converted = file.to_owned();
            converted.replace_range(index..index + marker.len(), "_no");
            return converted;
        }
    }
    file.to_owned()
}

#[derive(Debug, PartialEq, Eq)]
struct UnsupportedWarning {
    key: String,
    message: String,
}

fn unsupported_warning(command: &Command) -> UnsupportedWarning {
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

fn warning_is_new(warnings: &mut HashSet<String>, script: &str, key: &str) -> bool {
    warnings.insert(format!("{script}\0{key}"))
}

fn layer_animation_offset(animation: &LayerAnimation, now: f64) -> Vec2 {
    let progress = ((now - animation.started) / animation.duration).clamp(0.0, 1.0) as f32;
    let pulse = (progress * std::f32::consts::PI).sin();
    match animation.action.as_str() {
        "びっくり" | "ジャンプ" => vec2(0.0, -animation.size * pulse),
        "おじぎ" => vec2(0.0, animation.size * pulse),
        "うなづく" => vec2(
            0.0,
            animation.size * (progress * 2.0 * std::f32::consts::PI).sin().abs(),
        ),
        "うんうん" => vec2(
            0.0,
            animation.size * (progress * 4.0 * std::f32::consts::PI).sin().abs(),
        ),
        "いいえ" => vec2(
            animation.size * (progress * 3.0 * std::f32::consts::PI).sin(),
            0.0,
        ),
        "quake" | "縦揺れ" => vec2(
            0.0,
            animation.size * (progress * 10.0 * std::f32::consts::PI).sin() * (1.0 - progress),
        ),
        _ => Vec2::ZERO,
    }
}

fn quake_offset(effect: QuakeEffect, now: f64) -> Option<Vec2> {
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

fn flash_color(effect: FlashEffect, now: f64) -> Option<Color> {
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

fn draw_color_tone(tone: &ColorTone) {
    let color = match tone {
        ColorTone::Gray => Color::new(0.3, 0.3, 0.3, 0.34),
        ColorTone::Sepia(color) => Color::new(color.r, color.g * 0.75, color.b * 0.45, 0.30),
        ColorTone::Negative => Color::new(1.0, 1.0, 1.0, 0.38),
        ColorTone::Multiply(color) => Color::new(color.r, color.g, color.b, 0.28),
    };
    draw_rectangle(0.0, 0.0, STAGE_W, STAGE_H, color);
}

fn parse_hex_color(value: &str) -> Color {
    let value = value
        .trim()
        .trim_start_matches("0x")
        .trim_start_matches('#');
    let value = value.strip_prefix('x').unwrap_or(value);
    let rgb = u32::from_str_radix(value, 16).unwrap_or(0xffffff);
    Color::from_rgba((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255)
}

fn evaluate_flag_expression(flags: &mut HashMap<String, f64>, expression: &str) -> bool {
    let compact: String = expression
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    let Some((target, source)) = compact.split_once('=') else {
        return false;
    };
    if !target.starts_with("f.")
        || !target[2..]
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '_')
    {
        return false;
    }
    let value = if let Ok(value) = source.parse::<f64>() {
        value
    } else if let Some((name, delta)) = source.rsplit_once('+') {
        if name != target {
            return false;
        }
        let Ok(delta) = delta.parse::<f64>() else {
            return false;
        };
        flags.get(target).copied().unwrap_or(0.0) + delta
    } else if let Some((name, delta)) = source.rsplit_once('-') {
        if name != target {
            return false;
        }
        let Ok(delta) = delta.parse::<f64>() else {
            return false;
        };
        flags.get(target).copied().unwrap_or(0.0) - delta
    } else {
        return false;
    };
    flags.insert(target.to_owned(), value);
    true
}

fn prepare_preload_asset(item: PreloadItem, bytes: Vec<u8>) -> Result<PreparedAsset> {
    match item {
        PreloadItem::Image(key) => {
            let position = png_position(&bytes).map(|position| (position.x, position.y));
            let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
                .context("failed to decode preloaded PNG")?
                .into_rgba8();
            let width = u16::try_from(image.width()).context("preloaded image is too wide")?;
            let height = u16::try_from(image.height()).context("preloaded image is too tall")?;
            Ok(PreparedAsset::Image {
                key,
                width,
                height,
                rgba: image.into_raw(),
                position,
            })
        }
        PreloadItem::Sound(key) => Ok(PreparedAsset::Sound {
            key,
            bytes: prepare_sound_for_quad_snd(&bytes).unwrap_or(bytes),
        }),
    }
}

#[derive(Debug, Default)]
struct ScriptPreloadAssets {
    images: Vec<String>,
    sounds: Vec<String>,
}

fn script_preload_assets(assets: &AssetSource, script: &Script) -> ScriptPreloadAssets {
    let mut images = HashSet::new();
    let mut sounds = HashSet::new();

    let mut add_image = |file: &str, path: &str| {
        let base = image_base_path(path);
        for candidate in [format!("{base}/{file}.png"), format!("image/{file}.png")] {
            if assets.contains(&candidate) {
                images.insert(candidate);
                break;
            }
        }
    };

    for block in &script.blocks {
        for command in &block.commands {
            match command.name.as_str() {
                "bg" => {
                    if let Some(file) = command.string("file") {
                        add_image(file, command.string("path").unwrap_or(":bg/"));
                    }
                }
                "fg" => {
                    if let Some(file) = command.string("file") {
                        let path = command.string("path").unwrap_or(":fg/");
                        add_image(file, path);
                        if matches!(command.integer("mode"), Some(1 | 3)) {
                            let portrait_path = message_portrait_path(path);
                            add_image(&message_portrait_file(file), &portrait_path);
                            if let Some(face) = command.string("face") {
                                add_image(face, &portrait_path);
                            }
                        }
                        if let Some(face) = command.string("face") {
                            add_image(face, path);
                        }
                    }
                }
                "bgm" => {
                    if command.integer("stop") != Some(1)
                        && let Some(file) = command.string("file")
                    {
                        for candidate in [
                            format!("sound/bgm/{file}.ogg"),
                            format!("sound/bgm/{file}_a.ogg"),
                            format!("sound/bgm/{file}_b.ogg"),
                        ] {
                            if assets.contains(&candidate) {
                                sounds.insert(candidate);
                            }
                        }
                    }
                }
                "se" => {
                    if command.integer("stop") != Some(1)
                        && let Some(file) = command.string("file")
                    {
                        for candidate in [
                            format!("sound/se/{file}.ogg"),
                            format!("sound/bgv/{file}.ogg"),
                        ] {
                            if assets.contains(&candidate) {
                                sounds.insert(candidate);
                                break;
                            }
                        }
                    }
                }
                "lvo" => {
                    if command.integer("stop") != Some(1)
                        && let Some(file) = command.string("file")
                    {
                        let mut candidates = vec![format!("sound/bgv/{file}.ogg")];
                        if let Some(character) = command.string("ch") {
                            candidates.push(format!("sound/vo/{character}/{file}.ogg"));
                        }
                        candidates.push(format!("sound/vo/{file}.ogg"));
                        if let Some(candidate) = candidates
                            .into_iter()
                            .find(|candidate| assets.contains(candidate))
                        {
                            sounds.insert(candidate);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    let mut images = images.into_iter().collect::<Vec<_>>();
    let mut sounds = sounds.into_iter().collect::<Vec<_>>();
    images.sort();
    sounds.sort();
    ScriptPreloadAssets { images, sounds }
}

fn normalize_script_name(name: &str) -> String {
    if name.to_ascii_lowercase().ends_with(".ast") {
        name.to_owned()
    } else {
        format!("{name}.ast")
    }
}

#[derive(Clone, Copy)]
struct Viewport;
fn viewport() -> Viewport {
    Viewport
}
fn mouse_stage_position() -> Vec2 {
    vec2(
        mouse_position().0 * STAGE_W / screen_width(),
        mouse_position().1 * STAGE_H / screen_height(),
    )
}

fn png_position(bytes: &[u8]) -> Option<Vec2> {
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

fn stage_camera() -> Camera2D {
    Camera2D {
        target: vec2(STAGE_W / 2.0, STAGE_H / 2.0),
        zoom: vec2(2.0 / STAGE_W, 2.0 / STAGE_H),
        ..Default::default()
    }
}

fn image_base_path(tag_path: &str) -> String {
    let logical = tag_path.trim_matches('/').trim_start_matches(':');
    if logical == "sys" {
        "system/adv".to_owned()
    } else if let Some(path) = logical.strip_prefix("fa/") {
        format!("image/fg/{path}")
    } else if logical.starts_with("image/") {
        logical.to_owned()
    } else {
        format!("image/{logical}")
    }
}

fn draw_dialogue(line: &Dialogue, font: Option<&Font>, has_portrait: bool) {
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
        let lines = wrap_text(&line.text, font, font_size, text_width);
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
        draw_text_ex(
            &visual_line.text,
            text_left,
            y,
            TextParams {
                font,
                font_size,
                color: WHITE,
                ..Default::default()
            },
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
            let before_width = measure_text(before, font, font_size, 1.0).width;
            let base_width = measure_text(base, font, font_size, 1.0).width;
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

fn draw_hud(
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
        "{}  [A]Auto:{} [S]Skip:{} [H]Hide [F5]Save [F9]Load [Esc]End  {}{}",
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

fn draw_end(font: Option<&Font>, script: &str) {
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

fn draw_text_center(text: &str, x: f32, y: f32, size: f32, font: Option<&Font>, color: Color) {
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

#[derive(Debug)]
struct VisualLine {
    text: String,
    start: usize,
    end: usize,
}

fn wrap_text(text: &str, font: Option<&Font>, font_size: u16, max_width: f32) -> Vec<VisualLine> {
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
        if !line.is_empty() && measure_text(&candidate, font, font_size, 1.0).width > max_width {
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

fn load_script(assets: &AssetSource, name: &str) -> Result<Script> {
    let path = format!("script/{name}");
    let source = assets.read_string(&path)?;
    Script::load_source(&source, &path)
}

pub fn discover_scripts(assets: &AssetSource) -> Result<Vec<String>> {
    assets.list_scripts()
}

#[cfg(test)]
mod tests {
    use super::{
        Layer, apply_foreground_to, evaluate_flag_expression, foreground_changes_composition,
        image_base_path,
        media::{resolve_movie_key, staff_roll_duration},
        message_portrait_file, message_portrait_path, parse_hex_color, png_position,
        script_preload_assets, unsupported_warning, warning_is_new,
    };
    use crate::{
        assets::AssetSource,
        ast::Command,
        parser::{Table, Value, parse_document},
    };
    use std::collections::{HashMap, HashSet};

    #[test]
    fn resolves_nested_artemis_image_paths() {
        assert_eq!(image_base_path(":ev/ev_asu_04/"), "image/ev/ev_asu_04");
        assert_eq!(image_base_path(":sd/sd_com_01/"), "image/sd/sd_com_01");
        assert_eq!(image_base_path(":fg/"), "image/fg");
        assert_eq!(image_base_path(":fa/hiy/fa/"), "image/fg/hiy/fa");
        assert_eq!(image_base_path(":sys/"), "system/adv");
    }

    #[test]
    fn reads_artemis_position_from_png_comment() {
        let comment = b"comment\0pos,479,108,320,1096";
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&(comment.len() as u32).to_be_bytes());
        png.extend_from_slice(b"tEXt");
        png.extend_from_slice(comment);
        png.extend_from_slice(&[0; 4]);

        assert_eq!(
            png_position(&png),
            Some(macroquad::prelude::vec2(479.0, 108.0))
        );
    }

    #[test]
    fn reads_negative_artemis_position() {
        let comment = b"comment\0pos,232,-11,888,2720";
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend_from_slice(&(comment.len() as u32).to_be_bytes());
        png.extend_from_slice(b"tEXt");
        png.extend_from_slice(comment);
        png.extend_from_slice(&[0; 4]);

        assert_eq!(
            png_position(&png),
            Some(macroquad::prelude::vec2(232.0, -11.0))
        );
    }

    fn foreground_command(source: &str) -> Command {
        let root = parse_document(source).unwrap();
        Command {
            name: "fg".to_owned(),
            arguments: match &root.array[0] {
                Value::Table(table) => table.clone(),
                _ => panic!("expected command table"),
            },
        }
    }

    #[test]
    fn mode_one_creates_message_portrait_without_stage_layer() {
        let command = foreground_command(
            r#"{{"fg",ch="妃愛",file="hiy_noa0500",face="a0010",id=20,mode=1,path=":fg/hiy/no/"}}"#,
        );
        let mut foregrounds = vec![Layer {
            id: 20,
            character: Some("妃愛".to_owned()),
            file: "old_stage_portrait".to_owned(),
            face: None,
            path: ":fg/hiy/no/".to_owned(),
            x: 0.0,
            y: 0.0,
        }];
        let mut portraits = HashMap::new();

        apply_foreground_to(&mut foregrounds, &mut portraits, &command);

        assert!(foregrounds.is_empty());
        let portrait = portraits.get("妃愛").unwrap();
        assert_eq!(portrait.file, "hiy_noa0500");
        assert_eq!(portrait.face.as_deref(), Some("a0010"));
        assert_eq!(portrait.path, ":fa/hiy/fa/");
    }

    #[test]
    fn mode_three_creates_both_stage_layer_and_message_portrait() {
        let command = foreground_command(
            r#"{{"fg",ch="あすみ",file="asu_z1a0210",face="a0035",id=9,mode=3,path=":fg/asu/z1/"}}"#,
        );
        let mut foregrounds = Vec::<Layer>::new();
        let mut portraits = HashMap::new();

        apply_foreground_to(&mut foregrounds, &mut portraits, &command);

        assert_eq!(foregrounds.len(), 1);
        assert_eq!(foregrounds[0].file, "asu_z1a0210");
        assert_eq!(foregrounds[0].character.as_deref(), Some("あすみ"));
        let portrait = portraits.get("あすみ").unwrap();
        assert_eq!(portrait.file, "asu_noa0210");
        assert_eq!(portrait.path, ":fa/asu/fa/");
    }

    #[test]
    fn foreground_type_replacement_does_not_change_composition() {
        let existing = Layer {
            id: 13,
            character: Some("あすみ".to_owned()),
            file: "asu_z1a0500".to_owned(),
            face: Some("a0002".to_owned()),
            path: ":fg/asu/z1/".to_owned(),
            x: 0.0,
            y: 0.0,
        };
        let replacement = foreground_command(
            r#"{{"fg",ch="あすみ",file="asu_z1b0510",face="b0052",id=13,mode=3,path=":fg/asu/z1/"}}"#,
        );
        let addition = foreground_command(
            r#"{{"fg",ch="妃愛",file="hiy_z1a0500",face="a0010",id=9,mode=3,path=":fg/hiy/z1/"}}"#,
        );
        let removal = foreground_command(r#"{{"fg",id=13,mode=-1}}"#);

        assert!(!foreground_changes_composition(
            std::slice::from_ref(&existing),
            &replacement
        ));
        assert!(foreground_changes_composition(
            std::slice::from_ref(&existing),
            &addition
        ));
        assert!(foreground_changes_composition(&[existing], &removal));
    }

    #[test]
    fn converts_message_portrait_assets_like_artemis() {
        assert_eq!(message_portrait_file("hiy_noa0500"), "hiy_noa0500");
        assert_eq!(message_portrait_file("asu_z1a0210"), "asu_noa0210");
        assert_eq!(message_portrait_path(":fg/hiy/no/"), ":fa/hiy/fa/");
        assert_eq!(message_portrait_path(":fg/asu/z1/"), ":fa/asu/fa/");
    }

    #[test]
    fn describes_unsupported_foreground_animation() {
        let mut arguments = Table::default();
        arguments
            .fields
            .insert("act".to_owned(), Value::String("びっくり".to_owned()));
        arguments
            .fields
            .insert("ch".to_owned(), Value::String("あすみ".to_owned()));
        arguments
            .fields
            .insert("id".to_owned(), Value::Number(13.0));
        let command = Command {
            name: "fgact".to_owned(),
            arguments,
        };

        let warning = unsupported_warning(&command);
        assert_eq!(warning.key, "animation:fgact:びっくり");
        assert!(warning.message.contains("act=\"びっくり\""));
        assert!(warning.message.contains("ch=\"あすみ\""));
        assert!(warning.message.contains("id=13"));
    }

    #[test]
    fn describes_generic_unsupported_command() {
        let command = Command {
            name: "quake".to_owned(),
            arguments: Table::default(),
        };

        let warning = unsupported_warning(&command);
        assert_eq!(warning.key, "command:quake");
        assert!(warning.message.contains("unsupported command=\"quake\""));
    }

    #[test]
    fn parses_artemis_hex_colors() {
        let color = parse_hex_color("ff1493");
        assert!((color.r - 1.0).abs() < f32::EPSILON);
        assert!((color.g - 20.0 / 255.0).abs() < f32::EPSILON);
        assert!((color.b - 147.0 / 255.0).abs() < f32::EPSILON);
    }

    #[test]
    fn evaluates_supported_numeric_flag_expressions() {
        let mut flags = HashMap::new();
        assert!(evaluate_flag_expression(&mut flags, "f.hiy=f.hiy+1"));
        assert!(evaluate_flag_expression(&mut flags, "f.hiy = f.hiy + 1"));
        assert!(evaluate_flag_expression(&mut flags, "f.kyo22=1"));
        assert_eq!(flags.get("f.hiy"), Some(&2.0));
        assert_eq!(flags.get("f.kyo22"), Some(&1.0));
        assert!(!evaluate_flag_expression(&mut flags, "danger()"));
    }

    #[test]
    fn deduplicates_warnings_per_script_and_feature() {
        let mut warnings = HashSet::new();
        assert!(warning_is_new(
            &mut warnings,
            "scene_a.ast",
            "animation:fgact:びっくり"
        ));
        assert!(!warning_is_new(
            &mut warnings,
            "scene_a.ast",
            "animation:fgact:びっくり"
        ));
        assert!(warning_is_new(
            &mut warnings,
            "scene_b.ast",
            "animation:fgact:びっくり"
        ));
        assert!(warning_is_new(
            &mut warnings,
            "scene_a.ast",
            "animation:fgact:おじぎ"
        ));
    }

    #[test]
    fn collects_images_and_runtime_audio_from_current_script() {
        let root = std::path::Path::new("original_unpackedgame_files");
        if !root.is_dir() {
            return;
        }
        let assets = AssetSource::open(root).unwrap();
        let script = crate::ast::Script::load_source(
            r#"ast={{{"bg",file="bg001",path=":bg/"},{"fg",file="hiy_noa0500",face="a0010",path=":fg/hiy/no/",mode=3},{"bgm",file="bgm01"},{"se",file="se01"}}},text={},label={}"#,
            "preload-test",
        )
        .unwrap();

        let preload = script_preload_assets(&assets, &script);
        assert!(preload.images.iter().all(|path| assets.contains(path)));
        assert!(preload.sounds.iter().all(|path| assets.contains(path)));
    }

    #[test]
    fn resolves_opening_movie_alias() {
        let root = std::path::Path::new("original_unpackedgame_files");
        if root.is_dir() {
            let assets = AssetSource::open(root).unwrap();
            assert_eq!(
                resolve_movie_key(&assets, "op").as_deref(),
                Some("movie/mb/omt2rs7.mp4")
            );
        }
    }

    #[test]
    fn reads_staff_roll_timing_from_sli_labels() {
        let root = std::path::Path::new("original_unpackedgame_files");
        if root.is_dir() {
            let assets = AssetSource::open(root).unwrap();
            let duration = staff_roll_duration(&assets, "bgm_hiy").unwrap();
            assert!(duration > 240.0 && duration < 250.0);
        }
    }
}
