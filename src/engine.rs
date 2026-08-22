mod audio;
mod external_map;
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
    audio::{ogg_continuation_delay, ogg_duration, prepare_sound_for_quad_snd},
    external_map::ExternalMapLayout,
    graphics::{
        DialogueLayout, DialogueSprite, Viewport, draw_debug_info, draw_dialogue, draw_end,
        draw_hud, draw_settings, draw_text_center, image_animation_descriptor, image_candidates,
        mouse_stage_position, parse_image_animation, parse_image_composite, png_position,
        stage_camera, viewport,
    },
    media::{
        MovieDecoder, StaffImagePart, layer_video_alpha_path, movie_finished,
        resolve_layer_video_path, resolve_movie_path_with_extension, spawn_layer_video_decoder,
        spawn_movie_audio, spawn_movie_decoder, staff_image_base, staff_image_composite,
        staff_roll_duration,
    },
    scene::{
        activate_image_tweens, animation_frame_at, apply_background_layer_to,
        apply_background_movement_to, apply_foreground_movement_to, apply_framed_foreground_to,
        attach_foreground_to_frame, attach_image_animation, attach_image_composite,
        background_layer_from_command_with_skip, base_background_layer_from_command,
        draw_color_tone, evaluate_flag_condition, evaluate_flag_expression, flash_color,
        foreground_layer_transform_at, framed_foreground_offset, image_layer_transform_at,
        layer_animation_offset, layer_animation_zoom, message_portrait_file, message_portrait_path,
        parse_hex_color, quake_offset, unsupported_warning, video_layer_origin, warning_is_new,
    },
    script::{load_script, normalize_script_name, settings_path},
    settings::Settings,
};
use crate::{
    assets::AssetSource,
    ast::{Command, Dialogue, Position, RASPBERRY_MAP_ROUTES, Script},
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

const MAX_PRELOAD_WORKERS: usize = 4;

fn configured_stage_size(width: i64, height: i64) -> Vec2 {
    vec2(
        width.clamp(1, i64::from(u16::MAX)) as f32,
        height.clamp(1, i64::from(u16::MAX)) as f32,
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SaveData {
    script: String,
    block: usize,
    #[serde(default)]
    command: usize,
    background: Option<String>,
    #[serde(default)]
    base_background_layer: Option<ImageLayer>,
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

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
enum ImageTweenEasing {
    Linear,
    EaseInQuad,
    EaseInOutQuad,
    #[default]
    EaseOutQuad,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
struct ImageTweenChannel {
    from: f32,
    to: f32,
    duration: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
struct ImageTween {
    #[serde(default)]
    x: Option<ImageTweenChannel>,
    #[serde(default)]
    y: Option<ImageTweenChannel>,
    #[serde(default)]
    zoom: Option<ImageTweenChannel>,
    #[serde(default)]
    started: Option<f64>,
    #[serde(default)]
    easing: ImageTweenEasing,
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
    base_x: f32,
    #[serde(default)]
    base_y: f32,
    #[serde(default)]
    anchor_x: f32,
    #[serde(default)]
    anchor_y: f32,
    #[serde(default)]
    tween: ImageTween,
    #[serde(default)]
    level: f32,
    #[serde(default)]
    animation_frames: Vec<String>,
    #[serde(default)]
    animation_frame_seconds: f64,
    #[serde(default)]
    animation_started: f64,
    #[serde(default)]
    composite_pieces: Vec<ImageCompositePiece>,
    #[serde(default)]
    video: bool,
    #[serde(default)]
    video_looped: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct ImageCompositePiece {
    file: String,
    x: f32,
    y: f32,
}

#[derive(Debug, Clone, PartialEq)]
struct ImageComposite {
    base_x: f32,
    base_y: f32,
    anchor_x: f32,
    anchor_y: f32,
    pieces: Vec<ImageCompositePiece>,
}

struct LayerVideoPlayback {
    file: String,
    path: String,
    decoder: MovieDecoder,
    texture: Texture2D,
    received_frame: bool,
}

impl Drop for LayerVideoPlayback {
    fn drop(&mut self) {
        let _ = self.decoder.process.kill();
        let _ = self.decoder.process.wait();
    }
}

#[derive(Debug, Clone, PartialEq)]
struct ImageAnimation {
    base_x: f32,
    base_y: f32,
    anchor_x: f32,
    anchor_y: f32,
    frames: Vec<String>,
    frame_seconds: f64,
}

fn default_layer_zoom() -> f32 {
    1.0
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Layer {
    id: i64,
    character: Option<String>,
    #[serde(default)]
    position_group: String,
    file: String,
    face: Option<String>,
    path: String,
    x: f32,
    y: f32,
    #[serde(default = "default_layer_zoom")]
    zoom: f32,
    #[serde(default)]
    tween: ImageTween,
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
    #[serde(default)]
    entry_y: f32,
    #[serde(default)]
    frame_x: f32,
    #[serde(default)]
    frame_y: f32,
    #[serde(default)]
    center_x: f32,
    #[serde(default)]
    center_y: f32,
    #[serde(default)]
    configured_center_x: f32,
    #[serde(default)]
    configured_center_y: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MessagePortrait {
    character: String,
    file: String,
    face: Option<String>,
    path: String,
}

#[derive(Debug, Clone)]
struct DelayedMessageEvent {
    deadline: f64,
    commands: Vec<Command>,
}

#[derive(Debug, Clone)]
struct LayerAnimation {
    id: i64,
    action: String,
    started: f64,
    duration: f64,
    cycle_duration: f64,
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

#[derive(Debug, Clone, PartialEq)]
struct SceneSnapshot {
    background: Option<String>,
    base_background_layer: Option<ImageLayer>,
    background_layers: Vec<ImageLayer>,
    foregrounds: Vec<Layer>,
    framed_foregrounds: Vec<FramedForeground>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TransitionKind {
    CrossFade,
    Rule { texture: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TransitionInput {
    Disabled,
    Enabled,
    SkipAtStart,
}

#[derive(Debug, Clone)]
struct TransitionEffect {
    started: f64,
    source: SceneSnapshot,
    kind: TransitionKind,
    duration: f64,
    vague: f32,
    input: TransitionInput,
    post_wait: f64,
    blocking: bool,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ExternalMapMarker {
    choice_index: usize,
    route_index: usize,
    location: usize,
}

#[derive(Debug, Clone, PartialEq)]
struct ExternalMapState {
    background: String,
    sprites: String,
    markers: Vec<ExternalMapMarker>,
    layout: ExternalMapLayout,
}

#[derive(Debug, Clone, PartialEq)]
struct ExternalLinkButton {
    rect: Rect,
    url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct KeySkipTarget {
    key: String,
    file: Option<String>,
    label: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
struct BrandLogoState {
    texture: Option<String>,
    wait_milliseconds: f64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ChoiceDestination {
    Script { file: String, label: Option<String> },
    Label(String),
    Number(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ChoiceResolution {
    expression: Option<String>,
    destination: ChoiceDestination,
}

fn choice_option_caption(command: &Command, localized_caption: String) -> String {
    match command.string("text") {
        Some("select") | None => localized_caption,
        Some(caption) => caption.to_owned(),
    }
}

fn resolve_choice(choice: &Choice) -> ChoiceResolution {
    let destination = if let Some(file) = &choice.target_file {
        ChoiceDestination::Script {
            file: file.clone(),
            label: choice.target_label.clone(),
        }
    } else if let Some(label) = &choice.target_label {
        ChoiceDestination::Label(label.clone())
    } else {
        ChoiceDestination::Number(choice.number)
    };
    ChoiceResolution {
        expression: choice.expression.clone(),
        destination,
    }
}

fn auto_choice_number(auto: Option<i64>, finish01: u8) -> Option<usize> {
    (auto == Some(1) && finish01 < 2).then_some(usize::from(finish01) + 1)
}

#[cfg(test)]
fn move_external_map_focus(
    current: Option<usize>,
    markers: &[ExternalMapMarker],
    direction: i32,
) -> Option<usize> {
    move_external_map_focus_with_layout(current, markers, direction, &ExternalMapLayout::default())
}

fn move_external_map_focus_with_layout(
    current: Option<usize>,
    markers: &[ExternalMapMarker],
    direction: i32,
    layout: &ExternalMapLayout,
) -> Option<usize> {
    if markers.is_empty() {
        return None;
    }
    let current_marker = current
        .and_then(|choice_index| {
            markers
                .iter()
                .find(|marker| marker.choice_index == choice_index)
        })
        .unwrap_or(&markers[0]);
    let mut location = current_marker.location;
    for _ in 0..layout.buttons.len() {
        let button = layout.buttons.get(location - 1)?;
        location = if direction < 0 {
            button.up
        } else {
            button.down
        };
        if let Some(marker) = markers.iter().find(|marker| marker.location == location) {
            return Some(marker.choice_index);
        }
    }
    Some(current_marker.choice_index)
}

#[cfg(test)]
fn external_map_content(flags: &HashMap<String, f64>) -> (Vec<Choice>, Vec<ExternalMapMarker>) {
    external_map_content_with_layout(flags, &ExternalMapLayout::default())
}

fn external_map_content_with_layout(
    flags: &HashMap<String, f64>,
    layout: &ExternalMapLayout,
) -> (Vec<Choice>, Vec<ExternalMapMarker>) {
    let trial = flags.get("s.trial").copied().unwrap_or_default() != 0.0;
    let locations = layout.route_locations(trial);
    let mut choices = Vec::new();
    let mut markers = Vec::new();
    for (route_index, route) in RASPBERRY_MAP_ROUTES.iter().enumerate() {
        let current_progress = flags.get(route.flag).copied().unwrap_or_default();
        let Some((file, next_progress)) = route.destination(current_progress) else {
            continue;
        };
        let stage = if current_progress <= 0.0 {
            0
        } else {
            current_progress as usize
        };
        let choice_index = choices.len();
        choices.push(Choice {
            text: route.caption.to_owned(),
            target_file: Some(file.to_owned()),
            target_label: None,
            expression: Some(format!("{}={next_progress}", route.flag)),
            condition: None,
            number: choice_index + 1,
        });
        markers.push(ExternalMapMarker {
            choice_index,
            route_index,
            location: locations[route_index][stage.min(2)],
        });
    }
    (choices, markers)
}

fn choice_by_number(choices: &[Choice], number: usize) -> Option<Choice> {
    choices
        .iter()
        .find(|choice| choice.number == number)
        .cloned()
}

fn move_choice_focus(current: Option<usize>, choice_count: usize, direction: i32) -> Option<usize> {
    if choice_count == 0 || direction == 0 {
        return current.filter(|index| *index < choice_count);
    }
    Some(match current.filter(|index| *index < choice_count) {
        Some(index) if direction < 0 => (index + choice_count - 1) % choice_count,
        Some(index) => (index + 1) % choice_count,
        None if direction < 0 => choice_count - 1,
        None => 0,
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum WaitState {
    None,
    Dialogue,
    Timed(f64),
    Transition,
    Choice,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct BgmGainTween {
    from: f32,
    to: f32,
    started: f64,
    duration: f64,
    stop_when_complete: bool,
}

impl BgmGainTween {
    fn value_at(self, now: f64) -> f32 {
        if self.duration <= 0.0 {
            return self.to;
        }
        let progress = ((now - self.started) / self.duration).clamp(0.0, 1.0) as f32;
        self.from + (self.to - self.from) * progress
    }

    fn is_complete(self, now: f64) -> bool {
        self.duration <= 0.0 || now >= self.started + self.duration
    }
}

fn loop_voice_effective_gain(character: &str, voice_character: Option<&str>, gain: f32) -> f32 {
    if voice_character == Some(character) {
        0.0
    } else {
        gain
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct AudioGainTween {
    from: f32,
    to: f32,
    started: f64,
    duration: f64,
    stop_when_complete: bool,
}

impl AudioGainTween {
    fn new(from: f32, to: f32, milliseconds: f64, now: f64, stop: bool) -> Self {
        Self {
            from,
            to: to.clamp(0.0, 1.0),
            started: now,
            duration: milliseconds.max(0.0) / 1000.0,
            stop_when_complete: stop,
        }
    }

    fn value_at(self, now: f64) -> f32 {
        if self.duration <= 0.0 {
            return self.to;
        }
        let progress = ((now - self.started) / self.duration).clamp(0.0, 1.0) as f32;
        self.from + (self.to - self.from) * progress
    }

    fn is_complete(self, now: f64) -> bool {
        self.duration <= 0.0 || now >= self.started + self.duration
    }
}

#[derive(Debug, Clone)]
struct EffectPlayback {
    logical_file: String,
    active_key: String,
    gain: f32,
    tween: Option<AudioGainTween>,
    continued: bool,
}

impl EffectPlayback {
    fn gain_at(&self, now: f64) -> f32 {
        self.tween.map_or(self.gain, |tween| tween.value_at(now))
    }

    fn tween_gain(&mut self, target: f32, milliseconds: f64, now: f64, stop: bool) {
        self.tween = Some(AudioGainTween::new(
            self.gain_at(now),
            target,
            milliseconds,
            now,
            stop,
        ));
        self.gain = target.clamp(0.0, 1.0);
    }

    fn continue_same_target(&mut self, gain: f32, milliseconds: f64, now: f64) {
        self.continued = true;
        self.tween_gain(gain, milliseconds, now, false);
    }
}

#[derive(Debug, Clone)]
struct LoopVoicePlayback {
    // Retained as logical Artemis state; macroquad cannot query the native
    // playback's source or loop flag after play_sound starts it.
    #[allow(dead_code)]
    logical_file: String,
    active_key: String,
    character: String,
    #[allow(dead_code)]
    looped: bool,
    gain: f32,
    tween: Option<AudioGainTween>,
    ducked: bool,
}

impl LoopVoicePlayback {
    fn gain_at(&self, now: f64) -> f32 {
        self.tween.map_or(self.gain, |tween| tween.value_at(now))
    }

    fn tween_effective_gain(&mut self, target: f32, milliseconds: f64, now: f64, stop: bool) {
        self.tween = Some(AudioGainTween::new(
            self.gain_at(now),
            target,
            milliseconds,
            now,
            stop,
        ));
    }
}

#[derive(Debug, Clone)]
struct VoicePlayback {
    active_key: String,
    character: Option<String>,
    gain: f32,
    tween: Option<AudioGainTween>,
    ends_at: Option<f64>,
}

impl VoicePlayback {
    fn gain_at(&self, now: f64) -> f32 {
        self.tween.map_or(self.gain, |tween| tween.value_at(now))
    }

    fn stop_faded(&mut self, milliseconds: f64, now: f64) {
        self.tween = Some(AudioGainTween::new(
            self.gain_at(now),
            0.0,
            milliseconds,
            now,
            true,
        ));
        self.ends_at = None;
    }
}

#[derive(Debug, Clone)]
struct BgmPlayback {
    logical_track: String,
    active_key: String,
    continuation: Option<String>,
    continue_at: Option<f64>,
    loop_continuation: bool,
    gain: f32,
    pan: f32,
    tween: Option<BgmGainTween>,
}

impl BgmPlayback {
    fn gain_at(&self, now: f64) -> f32 {
        self.tween.map_or(self.gain, |tween| tween.value_at(now))
    }

    fn tween_gain(&mut self, target: f32, milliseconds: f64, now: f64, stop: bool) {
        let from = self.gain_at(now);
        let duration = (milliseconds.max(0.0)) / 1000.0;
        self.gain = target.clamp(0.0, 1.0);
        self.tween = Some(BgmGainTween {
            from,
            to: self.gain,
            started: now,
            duration,
            stop_when_complete: stop,
        });
    }

    fn update_same_track(&mut self, gain: f32, pan: Option<f32>, milliseconds: f64, now: f64) {
        if let Some(pan) = pan {
            self.pan = pan.clamp(-1.0, 1.0);
        }
        self.tween_gain(gain, milliseconds, now, false);
    }

    fn take_continuation_if_due(&mut self, now: f64) -> Option<String> {
        if !self.continue_at.is_some_and(|at| now >= at) {
            return None;
        }
        self.continue_at = None;
        self.continuation.take()
    }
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
    base_background_layer: Option<ImageLayer>,
    background_layers: Vec<ImageLayer>,
    layer_videos: HashMap<i64, LayerVideoPlayback>,
    foregrounds: Vec<Layer>,
    framed_foregrounds: Vec<FramedForeground>,
    frame_render_target: Option<RenderTarget>,
    frame_mask_material: Option<Material>,
    transition_mask_material: Option<Material>,
    portrait_candidates: HashMap<String, MessagePortrait>,
    active_portrait: Option<MessagePortrait>,
    delayed_message_events: VecDeque<DelayedMessageEvent>,
    layer_animations: Vec<LayerAnimation>,
    background_layer_animations: Vec<LayerAnimation>,
    framed_foreground_animations: HashMap<String, LayerAnimation>,
    quake: Option<QuakeEffect>,
    flash: Option<FlashEffect>,
    transition: Option<TransitionEffect>,
    // Native Artemis queues sync=0 image commands into its image buffer. This is
    // the unpresented destination composition; the fields above remain the scene
    // currently visible to the player until trans/extrans commits this snapshot.
    pending_scene_snapshot: Option<SceneSnapshot>,
    color_tone: Option<ColorTone>,
    flags: HashMap<String, f64>,
    save_title: String,
    unlocked_scenes: HashSet<String>,
    dialogue: Option<Dialogue>,
    external_link_button: Option<ExternalLinkButton>,
    key_skip_target: Option<KeySkipTarget>,
    brand_logo: Option<BrandLogoState>,
    choices: Vec<Choice>,
    focused_choice: Option<usize>,
    choice_mouse_position: Option<Vec2>,
    external_map: Option<ExternalMapState>,
    pending_choices: Vec<Choice>,
    wait: WaitState,
    bgm: Option<BgmPlayback>,
    fading_bgms: Vec<BgmPlayback>,
    voice_duck_restore_gain: Option<f32>,
    voice: Option<VoicePlayback>,
    loop_voices: HashMap<String, LoopVoicePlayback>,
    effects: HashMap<i64, EffectPlayback>,
    auto: bool,
    skip: bool,
    auto_started: f64,
    message_started: f64,
    message_visible: bool,
    settings: Settings,
    settings_ui: Option<SettingsUi>,
    status: String,
}

impl Engine {
    fn stage_size(&self) -> Vec2 {
        configured_stage_size(
            self.assets.config().logical_width,
            self.assets.config().logical_height,
        )
    }

    fn movie_dimensions(&self) -> (u32, u32) {
        let stage = self.stage_size();
        (stage.x as u32, stage.y as u32)
    }

    pub fn load(assets: AssetSource, script_name: &str) -> Result<Self> {
        let script_name = normalize_script_name(&assets, script_name);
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
            base_background_layer: None,
            background_layers: Vec::new(),
            layer_videos: HashMap::new(),
            foregrounds: Vec::new(),
            framed_foregrounds: Vec::new(),
            frame_render_target: None,
            frame_mask_material: None,
            transition_mask_material: None,
            portrait_candidates: HashMap::new(),
            active_portrait: None,
            delayed_message_events: VecDeque::new(),
            layer_animations: Vec::new(),
            background_layer_animations: Vec::new(),
            framed_foreground_animations: HashMap::new(),
            quake: None,
            flash: None,
            transition: None,
            pending_scene_snapshot: None,
            color_tone: None,
            flags: [
                ("s.windows".to_owned(), 1.0),
                ("s.android".to_owned(), 0.0),
                ("s.trial".to_owned(), 0.0),
                ("s.cs".to_owned(), 0.0),
            ]
            .into_iter()
            .collect(),
            save_title: String::new(),
            unlocked_scenes: HashSet::new(),
            dialogue: None,
            external_link_button: None,
            key_skip_target: None,
            brand_logo: None,
            choices: Vec::new(),
            focused_choice: None,
            choice_mouse_position: None,
            external_map: None,
            pending_choices: Vec::new(),
            wait: WaitState::None,
            bgm: None,
            fading_bgms: Vec::new(),
            voice_duck_restore_gain: None,
            voice: None,
            loop_voices: HashMap::new(),
            effects: HashMap::new(),
            auto: false,
            skip: false,
            auto_started: get_time(),
            message_started: get_time(),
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
            self.update_audio_playbacks();
            self.update_delayed_message_events();
            if self.should_advance() {
                self.advance().await?;
            }
            self.draw(viewport, font).await;
            next_frame().await;
            self.preload_next_asset().await;
        }
    }
}
