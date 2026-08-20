mod audio;
mod graphics;
mod media;
mod persistence;
mod playback;
mod preload;
mod render;
mod runtime;
mod scene;
mod script;
mod settings;
#[cfg(test)]
mod tests;

pub use self::script::discover_scripts;
use self::{
    audio::{ogg_duration, prepare_sound_for_quad_snd},
    graphics::{
        Viewport, draw_debug_info, draw_dialogue, draw_end, draw_hud, draw_settings,
        draw_text_center, image_animation_descriptor, image_candidates, mouse_stage_position,
        parse_image_animation, png_position, stage_camera, viewport,
    },
    media::{
        MOVIE_FRAME_BYTES, movie_finished, resolve_movie_path, spawn_movie_audio,
        spawn_movie_decoder, staff_image_parts, staff_roll_duration, staff_roll_spec,
    },
    scene::{
        animation_frame_at, apply_background_layer_to, apply_foreground_to,
        apply_framed_foreground_to, attach_foreground_to_frame, background_layer_from_command,
        draw_color_tone, evaluate_flag_condition, evaluate_flag_expression, flash_color,
        foreground_changes_composition, framed_foreground_offset, layer_animation_offset,
        message_portrait_file, message_portrait_path, parse_hex_color, quake_offset,
        unsupported_warning, warning_is_new,
    },
    script::{load_script, normalize_script_name, settings_path},
    settings::Settings,
};
use crate::{
    assets::AssetSource,
    ast::{Command, Dialogue, Position, Script},
};
use anyhow::{Context, Result};
use macroquad::{
    audio::{
        PlaySoundParams, Sound, load_sound_from_bytes, play_sound, set_sound_volume, stop_sound,
    },
    miniquad::{BlendFactor, BlendState, BlendValue, Equation, PipelineParams},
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
    #[serde(default)]
    command: usize,
    background: Option<String>,
    #[serde(default)]
    background_layers: Vec<ImageLayer>,
    foregrounds: Vec<(i64, String, Option<String>)>,
    #[serde(default)]
    framed_foregrounds: Vec<FramedForeground>,
    #[serde(default)]
    flags: HashMap<String, f64>,
    #[serde(default)]
    save_title: String,
    #[serde(default)]
    unlocked_scenes: HashSet<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct ImageLayer {
    id: i64,
    file: String,
    path: String,
    x: f32,
    y: f32,
    zoom: f32,
    alpha: f32,
    #[serde(default)]
    level: f32,
    #[serde(default)]
    animation_frames: Vec<String>,
    #[serde(default)]
    animation_frame_seconds: f64,
    #[serde(default)]
    animation_started: f64,
}

#[derive(Debug, Clone, PartialEq)]
struct ImageAnimation {
    frames: Vec<String>,
    frame_seconds: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Layer {
    id: i64,
    character: Option<String>,
    file: String,
    face: Option<String>,
    path: String,
    x: f32,
    y: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct FramedForeground {
    frame: String,
    character: Option<String>,
    background_file: String,
    background_path: String,
    foreground: Option<Layer>,
    started: f64,
    duration: f64,
    entry_x: f32,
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
    background_layers: Vec<ImageLayer>,
    foregrounds: Vec<Layer>,
    framed_foregrounds: Vec<FramedForeground>,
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
    expression: Option<String>,
    condition: Option<String>,
    number: usize,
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

#[derive(Debug, Clone, Copy)]
struct SettingsUi {
    selected: usize,
}

#[derive(Debug, Clone, Copy)]
struct DebugInfo<'a> {
    script: &'a str,
    position: Position,
    wait: WaitState,
    textures: usize,
    sounds: usize,
    layers: usize,
    warnings: usize,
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
    background_layers: Vec<ImageLayer>,
    foregrounds: Vec<Layer>,
    framed_foregrounds: Vec<FramedForeground>,
    frame_render_target: Option<RenderTarget>,
    frame_mask_material: Option<Material>,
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
    unlocked_scenes: HashSet<String>,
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
    message_started: f64,
    voice_ends_at: Option<f64>,
    message_visible: bool,
    settings: Settings,
    settings_ui: Option<SettingsUi>,
    status: String,
}

impl Engine {
    pub fn load(assets: AssetSource, script_name: &str) -> Result<Self> {
        let script_name = normalize_script_name(script_name);
        let script = load_script(&assets, &script_name)?;
        let settings = Settings::load(&settings_path(&assets));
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
            background_layers: Vec::new(),
            foregrounds: Vec::new(),
            framed_foregrounds: Vec::new(),
            frame_render_target: None,
            frame_mask_material: None,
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
            unlocked_scenes: HashSet::new(),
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
            message_started: get_time(),
            voice_ends_at: None,
            message_visible: true,
            settings,
            settings_ui: None,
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
}
