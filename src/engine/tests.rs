use super::{
    AudioGainTween, BgmPlayback, Choice, ChoiceDestination, ChoiceResolution, EffectPlayback,
    ExternalMapMarker, FramedForeground, ImageLayer, ImageTween, Layer, LayerAnimation,
    MessagePortrait, SaveData, SceneSnapshot, TransitionInput, auto_choice_number,
    choice_by_number, choice_option_caption, configured_stage_size, external_map_content,
    graphics::{
        DialogueLayout, image_animation_descriptor, image_base_path, image_candidates,
        parse_image_animation, parse_image_composite, png_position,
    },
    loop_voice_effective_gain,
    media::{
        layer_video_alpha_path, resolve_layer_video_path, resolve_movie_path,
        resolve_movie_path_with_extension, staff_image_base, staff_image_composite,
        staff_roll_duration,
    },
    move_choice_focus, move_external_map_focus,
    preload::script_preload_assets,
    render::{TRANSITION_MASK_FRAGMENT, TRANSITION_MASK_VERTEX, external_map_button_source_y},
    resolve_choice,
    runtime::{
        SystemVoiceAction, background_command_is_synchronous, background_transition_duration,
        background_transition_post_wait, commit_pending_scene, commit_pending_scene_for_wait,
        external_link_button, finish_scene_mutation, foreground_animation_defaults,
        foreground_animation_duration, foreground_changes_scene_composition,
        image_command_is_synchronous, key_skip_target, milliseconds_to_seconds, rule_mask_alpha,
        scene_unlock_name, system_voice_action, transition_duration, transition_input,
        transition_post_wait, transition_progress, transition_rule_name,
    },
    scene::{
        animation_frame_at, apply_background_layer_to, apply_background_movement_to,
        apply_foreground_movement_to, apply_foreground_to, apply_framed_foreground_to,
        attach_foreground_to_frame, attach_image_animation, attach_image_composite,
        background_layer_from_command, base_background_layer_from_command, evaluate_flag_condition,
        evaluate_flag_expression, foreground_changes_composition, foreground_layer_transform_at,
        framed_foreground_from_command, framed_foreground_offset, image_layer_transform_at,
        layer_animation_offset, layer_animation_zoom, message_portrait_file, message_portrait_path,
        parse_hex_color, unsupported_warning, video_layer_origin, warning_is_new,
    },
};
use crate::{
    assets::AssetSource,
    ast::{Command, Script},
    config::GameConfig,
    parser::{Table, Value, parse_document},
};
use macroquad::prelude::vec2;
use std::collections::{HashMap, HashSet};

#[test]
fn seleob_system_voice_commands_preserve_native_stop_and_play_semantics() {
    let command = |source: &str| {
        let root = parse_document(source).unwrap();
        let Value::Table(arguments) = root.array[0].clone() else {
            panic!("expected command table");
        };
        Command {
            name: arguments.string("0").unwrap_or("sysvo").to_owned(),
            arguments,
        }
    };

    let stop = command(r#"{{"sysvo",stop=1,time=250}}"#);
    assert_eq!(
        system_voice_action(&stop, false),
        SystemVoiceAction::Stop {
            milliseconds: 250.0
        }
    );
    assert_eq!(
        system_voice_action(&stop, true),
        SystemVoiceAction::Stop { milliseconds: 0.0 }
    );

    let play = command(r#"{{"sysvo",file="brand"}}"#);
    assert_eq!(
        system_voice_action(&play, false),
        SystemVoiceAction::Play { group: "brand" }
    );
}

#[test]
fn resolves_nested_artemis_image_paths() {
    let config = GameConfig::default();
    assert_eq!(
        image_base_path(&config, ":ev/ev_asu_04/"),
        "image/ev/ev_asu_04"
    );
    assert_eq!(
        image_base_path(&config, ":sd/sd_com_01/"),
        "image/sd/sd_com_01"
    );
    assert_eq!(image_base_path(&config, ":fg/"), "image/fg");
    assert_eq!(image_base_path(&config, ":fa/hiy/fa/"), "image/fg/hiy/fa");
    assert_eq!(image_base_path(&config, ":sys/"), "image/sys");
    assert_eq!(image_base_path(&config, ":ani/"), "image/anime");
    assert_eq!(
        image_base_path(&config, ":ani/effect/"),
        "image/anime/effect"
    );
    assert_eq!(image_base_path(&config, ":fgf/"), "image/sys");
    assert_eq!(
        image_base_path(&config, ":hev/route/"),
        "image/evmask/route"
    );
    assert_eq!(image_base_path(&config, ":rule/"), "image/rule");
    assert_eq!(image_base_path(&config, ":mask/"), "image/mask");
    assert_eq!(image_base_path(&config, ":line/"), "image/line");
    assert_eq!(
        image_animation_descriptor(&config, "line2", ":ani/"),
        "image/anime/line2.ipt"
    );
}

#[test]
fn resolves_image_names_with_extensions_and_embedded_paths() {
    let config = GameConfig::default();
    assert_eq!(
        image_candidates(&config, "bg001.png", ":bg/"),
        ["image/bg/bg001.png", "image/bg001.png"]
    );
    assert_eq!(
        image_candidates(&config, "image/ev/ev_com_01/event.png", ":bg/"),
        [
            "image/bg/image/ev/ev_com_01/event.png",
            "image/ev/ev_com_01/event.png"
        ]
    );
    assert_eq!(
        image_candidates(&config, "ev\\ev_com_01\\event", ":bg/"),
        [
            "image/bg/ev/ev_com_01/event.png",
            "image/ev/ev_com_01/event.png"
        ]
    );
}

#[test]
fn resolves_alias_prefixed_seleob_cg_names() {
    let config = GameConfig::from_table_source(
        r#"init={system={image_path="image/",fg_ext=".ipt"},mpath={image={cg="cg"}}}"#,
        "seleob table",
    )
    .unwrap();

    assert_eq!(
        image_candidates(&config, "cg_exbg01", ":cg/"),
        [
            "image/cg/cg_exbg01.ipt",
            "image/cg/exbg01.ipt",
            "image/cg_exbg01.ipt"
        ]
    );
}

#[test]
fn raspberry_dialogue_layout_uses_flat_font_and_message_window_tables() {
    let source = r#"init={game_title="ラズベリーキューブ",system={ui_path="pc/",fg_ext=".png"},lang={ja="uija/"}} csv={
        mw={face={x=0,y=420},bg01={file="mw/mw",x=0,y=515,w=1280,h=205,clip="0,0,1280,205"},name={file="mw/mw",x=264,y=477,w=208,h=52,clip="1056,244,208,52"},glyph01={file="mw/glyph",x=1181,y=633,w=44,h=50,loop=6,time=100}},
        font={name01={left="264",top="470",size="36",width="210",spacetop="10",style="outline",color="0xCF6086",outlinecolor="0xffffff"},adv01={left="360",top="552",size="46",width="760",rubysize="15",spacetop="0",spacemiddle="-14",spacebottom="-8",kerning="-3",style="outline",color="0xffffff",outlinecolor="0x74243f"}}
    }"#;
    let config = GameConfig::from_table_source(source, "Raspberry table").unwrap();

    let layout = DialogueLayout::from_config(&config);

    assert_eq!(
        layout.window,
        macroquad::prelude::Rect::new(0.0, 515.0, 1280.0, 205.0)
    );
    let window = layout.window_sprite.as_ref().unwrap();
    assert_eq!(window.key, "pc/uija/mw/mw.png");
    assert_eq!(window.destination, layout.window);
    assert_eq!(
        window.source,
        macroquad::prelude::Rect::new(0.0, 0.0, 1280.0, 205.0)
    );
    assert_eq!(
        (layout.body_left, layout.body_top, layout.body_width),
        (360.0, 552.0, 760.0)
    );
    assert_eq!(
        (
            layout.body_font_size,
            layout.body_ruby_size,
            layout.body_baseline_offset,
            layout.body_line_height,
            layout.body_kerning,
        ),
        (32, 15, 47.0, 39.0, -3.0)
    );
    assert_eq!(
        layout.speaker,
        macroquad::prelude::Rect::new(264.0, 470.0, 210.0, 52.0)
    );
    assert_eq!(layout.speaker_font_size, 36);
    assert_eq!(layout.speaker_baseline_offset, 46.0);
    assert_eq!(layout.speaker_color, parse_hex_color("CF6086"));
    assert_eq!(
        layout.speaker_outline_color,
        Some(macroquad::prelude::WHITE)
    );
    assert_eq!(layout.speaker_shadow_color, None);
    assert_eq!(layout.body_color, macroquad::prelude::WHITE);
    assert_eq!(layout.body_outline_color, Some(parse_hex_color("74243f")));
    assert_eq!(layout.body_shadow_color, None);
    let speaker = layout.speaker_sprite.as_ref().unwrap();
    assert_eq!(speaker.key, "pc/uija/mw/mw.png");
    assert_eq!(
        speaker.source,
        macroquad::prelude::Rect::new(1056.0, 244.0, 208.0, 52.0)
    );
    assert_eq!(
        layout.glyph,
        macroquad::prelude::Rect::new(1181.0, 633.0, 44.0, 50.0)
    );
    let glyph = layout.glyph_sprite.as_ref().unwrap();
    assert_eq!(glyph.key, "pc/uija/mw/glyph.png");
    assert_eq!(
        glyph.source,
        macroquad::prelude::Rect::new(0.0, 0.0, 44.0, 50.0)
    );
    assert_eq!((glyph.frames, glyph.frame_milliseconds), (7, 100.0));
    assert_eq!(layout.portrait_offset, vec2(0.0, 420.0));
}

#[test]
fn aibeya_image_names_suppress_the_dummy_message_name_sprite() {
    let source = r#"init={mw_name_image="on",system={ui_path="pc/",fg_ext=".png"},lang={ja="uija/"}} csv={
        mw={bg01={file="mw/bg01",x=0,y=575,w=1024,h=195},name={file="mw/name/name_dummy",x=13,y=569,w=192,h=42}},
        font={name01={left=13,top=569,size=36,width=192},adv01={left=115,top=605,size=38,width=750}}
    }"#;
    let config = GameConfig::from_table_source(source, "Aibeya table").unwrap();

    let layout = DialogueLayout::from_config(&config);

    assert!(config.message_names_are_images());
    assert_eq!(layout.speaker_sprite, None);
    assert_eq!(
        config.message_name_image("ja", "綾希"),
        Some(("pc/uija/mw/name/name_綾希.png".to_owned(), 13.0, 569.0))
    );
}

#[test]
fn real_raspberry_dialogue_layout_parses_string_encoded_font_metrics() {
    let root = std::path::Path::new("dev/unpacked_assets_raspberry");
    if !root.is_dir() {
        return;
    }
    let assets = AssetSource::open(root).unwrap();
    let layout = DialogueLayout::from_config(assets.config());

    assert_eq!(
        (
            layout.body_font_size,
            layout.body_ruby_size,
            layout.body_baseline_offset,
            layout.body_line_height,
            layout.body_kerning,
        ),
        (32, 15, 47.0, 39.0, -3.0)
    );
    assert_eq!(layout.body_outline_color, Some(parse_hex_color("74243f")));
    assert_eq!(layout.speaker_baseline_offset, 46.0);
    assert_eq!(layout.speaker_color, parse_hex_color("CF6086"));
    assert_eq!(
        layout.speaker_outline_color,
        Some(macroquad::prelude::WHITE)
    );
}

#[test]
fn hamidashi_dialogue_layout_uses_localized_body_font_and_mw_fallbacks() {
    let source = r#"init={} csv={mw={
        face={x=0,y=420},bg01={x=0,y=545,w=1280,h=176},name={x=326,y=507},glyph01={x=1085,y=657,w=24,h=24}
    }}"#;
    let mut config = GameConfig::from_table_source(source, "Hamidashi table").unwrap();
    config
        .apply_language_table_source(
            r#"lang={font={adv01={ja={left=360,top=550,size=40,width=740,rubysize=14,spacetop=0,spacemiddle=-12,spacebottom=-6,kerning=-2,shadow=1,color="0xffffff",outline=1,outlinecolor="0x251008",shadowcolor="0x251008"}},fgname={ja={left=340,top=507,size=50,width=400,spacetop=-11,shadow=1,color="0xF6E4B8",outline=1,outlinecolor="0x2A140B",shadowcolor="0x2A140B"}}}}"#,
            "Hamidashi Japanese table",
            "ja",
        )
        .unwrap();

    let layout = DialogueLayout::from_config(&config);

    assert_eq!(
        layout.window,
        macroquad::prelude::Rect::new(0.0, 545.0, 1280.0, 176.0)
    );
    assert_eq!(
        (layout.body_left, layout.body_top, layout.body_width),
        (360.0, 550.0, 740.0)
    );
    assert_eq!(
        (
            layout.body_font_size,
            layout.body_ruby_size,
            layout.body_baseline_offset,
            layout.body_line_height,
            layout.body_kerning,
        ),
        (28, 14, 42.0, 36.0, -2.0)
    );
    assert_eq!(layout.body_color, macroquad::prelude::WHITE);
    assert_eq!(layout.body_outline_color, Some(parse_hex_color("251008")));
    assert_eq!(layout.body_shadow_color, Some(parse_hex_color("251008")));
    assert_eq!(
        layout.speaker,
        macroquad::prelude::Rect::new(340.0, 507.0, 400.0, 48.0)
    );
    assert_eq!(layout.speaker_font_size, 39);
    assert_eq!(layout.speaker_baseline_offset, 39.0);
    assert_eq!(layout.speaker_color, parse_hex_color("F6E4B8"));
    assert_eq!(
        layout.speaker_outline_color,
        Some(parse_hex_color("2A140B"))
    );
    assert_eq!(layout.speaker_shadow_color, Some(parse_hex_color("2A140B")));
    assert_eq!(
        layout.glyph,
        macroquad::prelude::Rect::new(1085.0, 657.0, 24.0, 24.0)
    );
    assert_eq!(layout.portrait_offset, vec2(0.0, 420.0));
}

#[test]
fn aibeya_dialogue_layout_treats_zero_clip_as_full_window_sprite() {
    let root = std::path::Path::new("dev/unpacked_assets_aibeya");
    if !root.is_dir() {
        return;
    }
    let assets = AssetSource::open(root).unwrap();
    let config = assets.config();
    let layout = DialogueLayout::from_config(config);

    assert_eq!((config.logical_width, config.logical_height), (1024, 768));
    assert_eq!(
        layout.window,
        macroquad::prelude::Rect::new(0.0, 575.0, 1024.0, 195.0)
    );
    let window = layout.window_sprite.as_ref().unwrap();
    assert_eq!(window.key, "pc/uija/mw/bg01.png");
    assert_eq!(
        window.source,
        macroquad::prelude::Rect::new(0.0, 0.0, 1024.0, 195.0)
    );
    assert_eq!(layout.portrait_offset, vec2(0.0, 460.0));
    assert!(config.message_names_are_images());
    assert_eq!(layout.speaker_sprite, None);
    assert!(!config.message_portraits_enabled);
}

#[test]
fn dialogue_layout_keeps_legacy_values_when_metadata_is_absent() {
    let layout = DialogueLayout::from_config(&GameConfig::default());

    assert_eq!(
        layout.window,
        macroquad::prelude::Rect::new(45.0, 515.0, 1190.0, 170.0)
    );
    assert_eq!(
        (layout.body_left, layout.body_top, layout.body_width),
        (82.0, 548.0, 1090.0)
    );
    assert_eq!(layout.body_font_size, 28);
    assert_eq!(layout.portrait_offset, vec2(0.0, 420.0));
}

#[test]
fn resolves_raspberry_image_layout_from_table() {
    let config = GameConfig::from_table_source(
        r#"init={
            system={image_path="image/hd/",fg_ext=".png"},
            mpath={image={bg="bg",fa="face",ani="anime"}}
        }"#,
        "raspberry-test.tbl",
    )
    .unwrap();

    assert_eq!(image_base_path(&config, ":bg/"), "image/hd/bg");
    assert_eq!(
        image_base_path(&config, ":fa/hiy/fa/"),
        "image/hd/face/hiy/fa"
    );
    assert_eq!(
        image_candidates(&config, "bg001.png", ":bg/"),
        ["image/hd/bg/bg001.png", "image/hd/bg001.png"]
    );
    assert_eq!(
        image_candidates(&config, "tmn_nob0200", ":fa/mina/fa/"),
        [
            "image/hd/face/mina/fa/tmn_nob0200.png",
            "image/hd/face/mina/tmn_nob0200.png",
            "image/hd/tmn_nob0200.png"
        ]
    );
    assert_eq!(
        image_animation_descriptor(&config, "line2", ":ani/"),
        "image/hd/anime/line2.ipt"
    );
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

fn framed_foreground_command(source: &str) -> Command {
    let root = parse_document(source).unwrap();
    Command {
        name: "fgf".to_owned(),
        arguments: match &root.array[0] {
            Value::Table(table) => table.clone(),
            _ => panic!("expected command table"),
        },
    }
}

fn transition_command(source: &str) -> Command {
    let root = parse_document(source).unwrap();
    Command {
        name: "extrans".to_owned(),
        arguments: match &root.array[0] {
            Value::Table(table) => table.clone(),
            _ => panic!("expected command table"),
        },
    }
}

fn background_command(source: &str) -> Command {
    let root = parse_document(source).unwrap();
    Command {
        name: "bg".to_owned(),
        arguments: match &root.array[0] {
            Value::Table(table) => table.clone(),
            _ => panic!("expected command table"),
        },
    }
}

#[test]
fn parses_raspberry_external_link_button() {
    let command = background_command(
        r#"{{"addbtn",clip="880,620,400,100",url="http://madosoft.net/raspberry/"}}"#,
    );
    let button = external_link_button(&command).unwrap();

    assert_eq!(
        button.rect,
        macroquad::prelude::Rect::new(880.0, 620.0, 400.0, 100.0)
    );
    assert_eq!(button.url, "http://madosoft.net/raspberry/");
}

#[test]
fn external_link_button_clear_and_invalid_regions_are_absent() {
    assert!(external_link_button(&background_command(r#"{{"addbtn"}}"#)).is_none());
    assert!(
        external_link_button(&background_command(
            r#"{{"addbtn",clip="880,620,-1,100",url="https://example.com"}}"#,
        ))
        .is_none()
    );
}

#[test]
fn parses_and_clears_raspberry_key_skip_target() {
    let command = background_command(r#"{{"keyskip",key="MWCLICK",label="label_skip"}}"#);
    let target = key_skip_target(&command).unwrap();

    assert_eq!(target.key, "MWCLICK");
    assert_eq!(target.file, None);
    assert_eq!(target.label.as_deref(), Some("label_skip"));
    assert!(key_skip_target(&background_command(r#"{{"keyskip"}}"#)).is_none());
}

fn empty_scene(background: &str) -> SceneSnapshot {
    SceneSnapshot {
        background: Some(background.to_owned()),
        base_background_layer: None,
        background_layers: Vec::new(),
        foregrounds: Vec::new(),
        framed_foregrounds: Vec::new(),
    }
}

#[test]
fn native_image_sync_defaults_are_command_specific() {
    assert!(background_command_is_synchronous(&background_command(
        r#"{{"bg",file="bg001"}}"#
    )));
    assert!(!background_command_is_synchronous(&background_command(
        r#"{{"bg",file="cinema01",id=5}}"#
    )));
    assert!(!background_command_is_synchronous(&background_command(
        r#"{{"bg",file="bg001",sync=0}}"#
    )));
    assert!(background_command_is_synchronous(&background_command(
        r#"{{"bg",file="cinema01",id=5,sync=1}}"#
    )));
    assert!(!image_command_is_synchronous(&foreground_command(
        r#"{{"fg",file="hiy_z1a0500",mode=3}}"#
    )));
    assert!(image_command_is_synchronous(&framed_foreground_command(
        r#"{{"fgf",frame="frame_ctr",mode=-1,sync=1}}"#
    )));
}

#[test]
fn synchronous_backgrounds_serialize_the_kano_end_black_and_ev_transitions() {
    let black = background_command(
        r#"{{"bg",file="black",path=":bg/",rule="rule_001",time=1000,vague=40,wait=250}}"#,
    );
    let ev = background_command(
        r#"{{"bg",ax=1280,ay=720,bx=-640,by=-360,file="zev_kan_05a",path=":ev/ev_kan_05/",rule="rule_001",set="ev_kan_05",speed=95000,vague=40,x=-450,x2=500,y=300,y2=-150}}"#,
    );

    assert!(background_command_is_synchronous(&black));
    assert!(background_command_is_synchronous(&ev));
    assert_eq!(background_transition_duration(&black, false, 400.0), 1.0);
    assert_eq!(background_transition_post_wait(&black, false), 0.25);
    assert_eq!(background_transition_duration(&ev, false, 500.0), 0.5);
    assert_eq!(background_transition_post_wait(&ev, false), 0.0);

    let no_transition = background_command(r#"{{"bg",file="black",notrans=1,time=1000,wait=250}}"#);
    let sub_frame = background_command(r#"{{"bg",file="black",time=1}}"#);
    assert_eq!(
        background_transition_duration(&no_transition, false, 400.0),
        0.0
    );
    assert_eq!(
        background_transition_duration(&sub_frame, false, 400.0),
        0.0
    );
    assert_eq!(background_transition_duration(&black, true, 400.0), 0.0);
    assert_eq!(background_transition_post_wait(&black, true), 0.0);
}

#[test]
fn buffered_image_composition_stays_hidden_until_transition_commit() {
    let mut visible = empty_scene("old_bg");
    visible.foregrounds.push(Layer {
        id: 20,
        character: Some("old".to_owned()),
        position_group: String::new(),
        file: "old_fg".to_owned(),
        face: None,
        path: ":fg/".to_owned(),
        x: 0.0,
        y: 0.0,
        zoom: 1.0,
        tween: ImageTween::default(),
    });
    let original = visible.clone();
    let mut pending = None;

    let mut destination = visible.clone();
    destination.background = Some("new_bg".to_owned());
    destination.foregrounds.clear();
    assert!(finish_scene_mutation(&mut visible, &mut pending, destination, false).is_none());

    let mut destination = pending.take().unwrap();
    apply_foreground_to(
        &mut destination.foregrounds,
        &mut HashMap::new(),
        &foreground_command(r#"{{"fg",ch="妃愛",file="hiy_z1a0500",id=9,mode=3,sync=0}}"#),
    );
    assert!(finish_scene_mutation(&mut visible, &mut pending, destination, false).is_none());

    assert_eq!(visible, original);
    let source = commit_pending_scene(&mut visible, &mut pending, 42.0).unwrap();
    assert_eq!(source, original);
    assert_eq!(visible.background.as_deref(), Some("new_bg"));
    assert_eq!(visible.foregrounds.len(), 1);
    assert_eq!(visible.foregrounds[0].file, "hiy_z1a0500");
    assert!(pending.is_none());
}

#[test]
fn ex_wait_flushes_buffered_id_background_like_native_image_loop() {
    let mut visible = empty_scene("old_bg");
    let original = visible.clone();
    let command = background_command(r#"{{"bg",file="catch04",id=9,lv=9,path=":cg/",time=500}}"#);
    let layer = background_layer_from_command(&command).unwrap();
    let mut destination = visible.clone();
    apply_background_layer_to(&mut destination.background_layers, layer);
    let mut pending = Some(destination);

    let source = commit_pending_scene_for_wait(&mut visible, &mut pending, 42.0).unwrap();

    assert_eq!(source, original);
    assert!(pending.is_none());
    assert_eq!(visible.background_layers.len(), 1);
    assert_eq!(visible.background_layers[0].id, 9);
    assert_eq!(visible.background_layers[0].file, "catch04");
    assert_eq!(visible.background_layers[0].path, ":cg/");
    assert_eq!(visible.background_layers[0].level, 9.0);
}

#[test]
fn consecutive_dialogue_boundaries_present_each_buffered_ev_difference() {
    let mut visible = empty_scene("ev_asu_03a");
    let mut pending = None;

    for expected in ["ev_asu_03b", "ev_asu_03c", "ev_asu_03a"] {
        let mut destination = visible.clone();
        destination.background = Some(expected.to_owned());
        assert!(finish_scene_mutation(&mut visible, &mut pending, destination, false).is_none());

        let source = commit_pending_scene_for_wait(&mut visible, &mut pending, 42.0).unwrap();
        assert_ne!(source.background, visible.background);
        assert_eq!(visible.background.as_deref(), Some(expected));
        assert!(pending.is_none());
    }
}

#[test]
fn configured_stage_dimensions_support_raspberry_and_hamidashi_safely() {
    assert_eq!(configured_stage_size(1280, 720), vec2(1280.0, 720.0));
    // Hamidashi's 1920×1080 Windows output declares game_scale={1280,720};
    // stage projection receives that logical pair rather than the output pair.
    assert_eq!(configured_stage_size(1280, 720), vec2(1280.0, 720.0));
    assert_eq!(configured_stage_size(0, -1), vec2(1.0, 1.0));
    assert_eq!(
        configured_stage_size(i64::MAX, i64::MAX),
        vec2(f32::from(u16::MAX), f32::from(u16::MAX))
    );
}

#[test]
fn transition_milliseconds_convert_and_progress_exactly() {
    assert_eq!(transition_duration(Some(0.0), 400.0), 0.0);
    assert_eq!(transition_duration(Some(500.0), 400.0), 0.5);
    assert_eq!(transition_duration(Some(1000.0), 400.0), 1.0);
    assert_eq!(transition_duration(None, 400.0), 0.4);
    assert_eq!(transition_duration(None, 500.0), 0.5);
    assert_eq!(milliseconds_to_seconds(250.0), 0.25);
    assert_eq!(transition_progress(10.0, 0.0, 10.0), 1.0);
    assert_eq!(transition_progress(10.0, 0.5, 10.25), 0.5);
    assert_eq!(transition_progress(10.0, 1.0, 11.0), 1.0);
}

#[test]
fn background_transition_uses_configured_default_but_preserves_command_override() {
    let defaulted = background_command(r#"{{"bg",file="black"}}"#);
    let explicit = background_command(r#"{{"bg",file="black",time=750}}"#);

    assert_eq!(
        background_transition_duration(&defaulted, false, 1_000.0),
        1.0
    );
    assert_eq!(
        background_transition_duration(&defaulted, false, 400.0),
        0.4
    );
    assert_eq!(
        background_transition_duration(&explicit, false, 1_000.0),
        0.75
    );
}

#[test]
fn transition_input_matches_native_zero_one_two_policy() {
    assert_eq!(transition_input(None), TransitionInput::Enabled);
    assert_eq!(transition_input(Some(0)), TransitionInput::Disabled);
    assert_eq!(transition_input(Some(1)), TransitionInput::Enabled);
    assert_eq!(transition_input(Some(2)), TransitionInput::SkipAtStart);
}

#[test]
fn transition_rule_names_and_post_wait_match_lua_wrapper() {
    assert_eq!(
        transition_rule_name(&transition_command(r#"{{"extrans",rule=8}}"#)).as_deref(),
        Some("008")
    );
    assert_eq!(
        transition_rule_name(&transition_command(r#"{{"extrans",rule="rule_001"}}"#)).as_deref(),
        Some("rule_001")
    );
    assert_eq!(transition_post_wait(0.25, false), 0.25);
    assert_eq!(transition_post_wait(0.25, true), 0.0);
}

#[test]
fn rule_transition_reveals_black_to_white_with_vague_boundary() {
    assert_eq!(rule_mask_alpha(0.0, 0.0, 0.0), 0.0);
    assert_eq!(rule_mask_alpha(0.0, 0.01, 0.0), 1.0);
    assert_eq!(rule_mask_alpha(1.0, 0.99, 0.0), 0.0);
    assert_eq!(rule_mask_alpha(1.0, 1.0, 0.0), 1.0);

    let progress = 128.0 / 295.0;
    assert_eq!(rule_mask_alpha(108.0 / 255.0, progress, 40.0), 0.5);
    assert_eq!(rule_mask_alpha(88.0 / 255.0, progress, 40.0), 1.0);
    assert_eq!(rule_mask_alpha(128.0 / 255.0, progress, 40.0), 0.0);
}

#[test]
fn rule_transition_masks_destination_layers_in_stage_space() {
    assert!(TRANSITION_MASK_VERTEX.contains("rule_uv = position.xy / vec2(1280.0, 720.0);"));
    assert!(TRANSITION_MASK_VERTEX.contains("color = color0 / 255.0;"));
    assert!(TRANSITION_MASK_FRAGMENT.contains("texture2D(Texture, uv) * color"));
    assert!(TRANSITION_MASK_FRAGMENT.contains("uniform sampler2D RuleMask;"));
    assert!(TRANSITION_MASK_FRAGMENT.contains("texture2D(RuleMask, rule_uv).r"));
    assert!(TRANSITION_MASK_FRAGMENT.contains("vec4(destination.rgb, destination.a * mask)"));
    assert!(!TRANSITION_MASK_FRAGMENT.contains("_ScreenTexture"));
    assert!(!TRANSITION_MASK_FRAGMENT.contains("sampler2D Destination"));
}

#[test]
fn synchronous_image_composition_is_installed_immediately() {
    let mut visible = empty_scene("old_bg");
    let original = visible.clone();
    let mut destination = visible.clone();
    destination.background = Some("new_bg".to_owned());
    let mut pending = None;

    let source = finish_scene_mutation(&mut visible, &mut pending, destination, true).unwrap();

    assert_eq!(source, original);
    assert_eq!(visible.background.as_deref(), Some("new_bg"));
    assert!(pending.is_none());
}

#[test]
fn transition_rules_are_collected_from_the_artemis_rule_directory() {
    let root = std::path::Path::new("root.pfs");
    if !root.is_file() {
        return;
    }
    let assets = AssetSource::open(root).unwrap();
    let script = crate::ast::Script::load_source(
        r#"ast={{{"extrans",rule="008b",time=500}}},text={},label={}"#,
        "transition-preload-test",
    )
    .unwrap();
    let preload = script_preload_assets(&assets, &script);
    assert_eq!(preload.images, ["image/rule/008b.png"]);
}

#[test]
fn id_background_command_creates_overlay_layer_like_artemis() {
    let command = background_command(
        r#"{{"bg",alpha=192,file="cinema01",id=5,lv=5,path=":sys/",rule="cinema",sync=0,time=400,vague=40}}"#,
    );

    let layer = background_layer_from_command(&command).unwrap();

    assert_eq!(
        layer,
        ImageLayer {
            id: 5,
            file: "cinema01".to_owned(),
            path: ":sys/".to_owned(),
            x: 0.0,
            y: 0.0,
            zoom: 1.0,
            alpha: 192.0 / 255.0,
            base_x: 0.0,
            base_y: 0.0,
            anchor_x: 640.0,
            anchor_y: 360.0,
            tween: ImageTween::default(),
            level: 5.0,
            animation_frames: Vec::new(),
            animation_frame_seconds: 0.0,
            animation_started: 0.0,
            composite_pieces: Vec::new(),
            video: false,
            video_looped: false,
        }
    );
}

#[test]
fn background_overlay_replaces_layer_with_same_id() {
    let mut layers = vec![ImageLayer {
        id: 5,
        file: "old".to_owned(),
        path: ":sys/".to_owned(),
        x: 0.0,
        y: 0.0,
        zoom: 1.0,
        alpha: 1.0,
        base_x: 0.0,
        base_y: 0.0,
        anchor_x: 640.0,
        anchor_y: 360.0,
        tween: ImageTween::default(),
        level: 0.0,
        animation_frames: Vec::new(),
        animation_frame_seconds: 0.0,
        animation_started: 0.0,
        composite_pieces: Vec::new(),
        video: false,
        video_looped: false,
    }];
    let replacement = background_layer_from_command(&background_command(
        r#"{{"bg",file="cinema01",id=5,path=":sys/",alpha=192}}"#,
    ))
    .unwrap();

    apply_background_layer_to(&mut layers, replacement);

    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0].file, "cinema01");
    assert_eq!(layers[0].alpha, 192.0 / 255.0);
}

#[test]
fn henpri_movie_background_creates_looping_video_overlay_metadata() {
    let command = background_command(
        r#"{{"bg",bx=800,by=450,file="snow03",id=8,loop=-1,lv=8,movie=1,path=":ani/",time=1000}}"#,
    );
    let layer = background_layer_from_command(&command).unwrap();

    assert!(layer.video);
    assert!(layer.video_looped);
    assert_eq!(layer.id, 8);
    assert_eq!(layer.level, 8.0);
    assert_eq!((layer.base_x, layer.base_y), (800.0, 450.0));
    assert_eq!(
        video_layer_origin(&layer, 1600.0, 900.0, 0.0),
        vec2(0.0, 0.0)
    );
}

#[test]
fn layer_video_discovers_documented_ogv_alpha_companion() {
    let root = std::env::temp_dir().join(format!("artemis-layer-alpha-{}", std::process::id()));
    let color = root.join("snow03.ogv");
    let alpha = root.join("snow03_m.ogv");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(&color, []).unwrap();
    assert_eq!(layer_video_alpha_path(&color), None);
    std::fs::write(&alpha, []).unwrap();
    assert_eq!(layer_video_alpha_path(&color), Some(alpha));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn resolves_layer_video_from_artemis_image_alias() {
    let root = std::env::temp_dir().join(format!("artemis-layer-video-{}", std::process::id()));
    let assets_root = root.join("dev/unpacked_assets_henpri");
    let external_root = root.join("gamepfs/henpri");
    let video = assets_root.join("image/anime/eyecatch.ogv");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(video.parent().unwrap()).unwrap();
    std::fs::create_dir_all(assets_root.join("script")).unwrap();
    std::fs::create_dir_all(&external_root).unwrap();
    std::fs::write(&video, []).unwrap();
    let assets = AssetSource::open_with_external_root(&assets_root, external_root).unwrap();

    assert_eq!(
        resolve_layer_video_path(&assets, "eyecatch", ":ani/").unwrap(),
        video
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn resolves_real_henpri_movie_backgrounds_when_launcher_selects_archive() {
    let assets_root = std::path::Path::new("dev/unpacked_assets_henpri");
    let external_root = std::path::Path::new("gamepfs/henpri");
    let archive = external_root.join("root.pfs");
    if !assets_root.is_dir() || !archive.is_file() {
        return;
    }
    let assets = AssetSource::open_with_external_root(&archive, external_root.to_owned()).unwrap();

    let snow = resolve_layer_video_path(&assets, "snow03", ":ani/").unwrap();
    assert_eq!(snow, assets_root.join("image/anime/snow03.ogv"));
    assert_eq!(
        layer_video_alpha_path(&snow).unwrap(),
        assets_root.join("image/anime/snow03_m.ogv")
    );
    assert_eq!(
        resolve_layer_video_path(&assets, "eyecatch", ":ani/").unwrap(),
        assets_root.join("image/anime/eyecatch.ogv")
    );
}

#[test]
fn base_background_command_does_not_create_overlay_layer() {
    let command = background_command(r#"{{"bg",file="bg001",path=":bg/"}}"#);
    assert!(background_layer_from_command(&command).is_none());
}

#[test]
fn background_animation_movement_is_relative_and_zoom_is_absolute() {
    let mut base = Some(
        base_background_layer_from_command(
            &background_command(r#"{{"bg",file="zbg06c",x=100,y=-50,zoom=120}}"#),
            false,
        )
        .unwrap(),
    );
    let command = background_command(
        r#"{{"cgact",stage="zbg06",act="移動",x=40,y=10,zoom=90,time=1000,ease="none"}}"#,
    );

    assert!(apply_background_movement_to(
        &mut base,
        &mut [],
        &command,
        5.0,
        false
    ));
    let layer = base.unwrap();
    let start = image_layer_transform_at(&layer, 5.0);
    assert_eq!((start.0, start.1), (100.0, -50.0));
    assert!((start.2 - 1.2).abs() < 0.000_001);
    let middle = image_layer_transform_at(&layer, 5.5);
    assert_eq!((middle.0, middle.1), (120.0, -45.0));
    assert!((middle.2 - 1.05).abs() < 0.000_001);
    let end = image_layer_transform_at(&layer, 6.0);
    assert_eq!((end.0, end.1), (140.0, -40.0));
    assert!((end.2 - 0.9).abs() < 0.000_001);
}

#[test]
fn background_animation_targets_matching_overlay_id_and_level() {
    let mut layers = [background_layer_from_command(&background_command(
        r#"{{"bg",file="cinema01",id=9,lv=9,x=600,path=":cg/"}}"#,
    ))
    .unwrap()];
    let command =
        background_command(r#"{{"cgact",id=9,lv=9,act="移動",x=100,time=20000,file="cinema01"}}"#);

    assert!(apply_background_movement_to(
        &mut None,
        &mut layers,
        &command,
        10.0,
        true
    ));
    assert_eq!(image_layer_transform_at(&layers[0], 10.0).0, 700.0);
    assert_eq!(layers[0].tween, ImageTween::default());
}

#[test]
fn background_tween_parses_native_axes_durations_and_coordinates() {
    let command = background_command(
        r#"{{"bg",ax=1280,ay=720,bx=-640,by=-360,file="zbg018_a",speed=120000,x=-640,x2=640,y=100,y2=100,z2=120,zoom=100,zsp=500}}"#,
    );
    let layer = base_background_layer_from_command(&command, false).unwrap();

    assert_eq!((layer.base_x, layer.base_y), (-640.0, -360.0));
    assert_eq!((layer.anchor_x, layer.anchor_y), (1280.0, 720.0));
    assert_eq!(layer.tween.x.unwrap().duration, 120.0);
    assert_eq!(layer.tween.y.unwrap().duration, 120.0);
    assert_eq!(layer.tween.zoom.unwrap().duration, 0.5);
    assert_eq!((layer.x, layer.y, layer.zoom), (-640.0, 100.0, 1.0));
}

#[test]
fn background_tween_keeps_unspecified_axes_static() {
    let x_only = base_background_layer_from_command(
        &background_command(r#"{{"bg",file="zbg",speed=500,x=100,x2=0}}"#),
        false,
    )
    .unwrap();
    assert!(x_only.tween.x.is_some());
    assert!(x_only.tween.y.is_none());

    let y_only = base_background_layer_from_command(
        &background_command(r#"{{"bg",file="zbg",speed=500,y=100,y2=0}}"#),
        false,
    )
    .unwrap();
    assert!(y_only.tween.x.is_none());
    assert!(y_only.tween.y.is_some());
}

#[test]
fn background_tween_samples_start_middle_and_end_per_axis() {
    let command = background_command(
        r#"{{"bg",file="zbg",ease="none",x=100,x2=0,xsp=500,y=-100,y2=100,ysp=1000,z2=120,zoom=100,zsp=500}}"#,
    );
    let mut layer = base_background_layer_from_command(&command, false).unwrap();
    layer.tween.started = Some(10.0);

    let start = image_layer_transform_at(&layer, 10.0);
    assert_eq!((start.0, start.1), (0.0, 100.0));
    assert!((start.2 - 1.2).abs() < 0.000_001);
    let middle = image_layer_transform_at(&layer, 10.25);
    assert_eq!((middle.0, middle.1), (50.0, 50.0));
    assert!((middle.2 - 1.1).abs() < 0.000_001);
    assert_eq!(image_layer_transform_at(&layer, 11.0), (100.0, -100.0, 1.0));
}

#[test]
fn pending_background_tween_is_frozen_until_commit_timestamp() {
    let command =
        background_command(r#"{{"bg",file="zbg",ease="none",speed=80000,sync=0,y=-360,y2=360}}"#);
    let layer = base_background_layer_from_command(&command, false).unwrap();
    assert_eq!(image_layer_transform_at(&layer, 999.0).1, 360.0);

    let mut visible = empty_scene("old");
    let mut destination = visible.clone();
    destination.background = None;
    destination.base_background_layer = Some(layer);
    let mut pending = Some(destination);
    commit_pending_scene(&mut visible, &mut pending, 42.0).unwrap();
    let presented = visible.base_background_layer.as_ref().unwrap();
    assert_eq!(presented.tween.started, Some(42.0));
    assert_eq!(image_layer_transform_at(presented, 42.0).1, 360.0);
    assert_eq!(image_layer_transform_at(presented, 82.0).1, 0.0);
}

#[test]
fn skipped_background_tween_uses_native_terminal_values() {
    let command = background_command(
        r#"{{"bg",file="zbg",speed=120000,x=-640,x2=640,y=100,y2=-100,z2=120,zoom=100}}"#,
    );
    let layer = base_background_layer_from_command(&command, true).unwrap();
    assert_eq!(image_layer_transform_at(&layer, 0.0), (-640.0, 100.0, 1.0));
    assert_eq!(layer.tween, ImageTween::default());
}

#[test]
fn old_save_without_background_tween_fields_remains_deserializable() {
    let json = r#"{
        "script":"start", "block":0, "background":"image/bg/bg001.png",
        "background_layers":[{"id":5,"file":"cinema01","path":":sys/","x":0.0,"y":0.0,"zoom":1.0,"alpha":1.0}],
        "foregrounds":[]
    }"#;
    let save: SaveData = serde_json::from_str(json).unwrap();

    assert!(save.base_background_layer.is_none());
    assert_eq!(save.background_layers[0].tween, ImageTween::default());
    assert_eq!(save.background_layers[0].base_x, 0.0);
    assert!(!save.background_layers[0].video);
    assert!(!save.background_layers[0].video_looped);
}

#[test]
fn parses_and_attaches_artemis_cut_image_composite() {
    let source = r#"ipt = {
        mode = "cut",
        base = {"zbg_90_1a", x=-640, y=-360, w=2560, h=1440, ax=1280, ay=720},
        {id=1, file="zbg_90_1a_01", x=0, y=0},
        {id=2, file="zbg_90_1a_02", x=2048, y=0},
    }"#;
    let composite = parse_image_composite(source).unwrap();
    assert_eq!((composite.base_x, composite.base_y), (-640.0, -360.0));
    assert_eq!((composite.anchor_x, composite.anchor_y), (1280.0, 720.0));
    assert_eq!(composite.pieces.len(), 2);
    assert_eq!(composite.pieces[1].file, "zbg_90_1a_02");
    assert_eq!(
        (composite.pieces[1].x, composite.pieces[1].y),
        (2048.0, 0.0)
    );

    let command = background_command(
        r#"{{"bg",file="zbg_90_1a",path=":bg/",speed=120000,time=3000,x=-640,x2=640,y=0,y2=0}}"#,
    );
    let mut layer = base_background_layer_from_command(&command, false).unwrap();
    attach_image_composite(&mut layer, &command, composite);
    assert_eq!((layer.base_x, layer.base_y), (-640.0, -360.0));
    assert_eq!((layer.anchor_x, layer.anchor_y), (1280.0, 720.0));
    assert_eq!(layer.composite_pieces.len(), 2);

    let override_command =
        background_command(r#"{{"bg",file="zbg_90_1a",bx=-10,by=-20,ax=100,ay=200}}"#);
    let mut override_layer = base_background_layer_from_command(&override_command, false).unwrap();
    attach_image_composite(
        &mut override_layer,
        &override_command,
        parse_image_composite(source).unwrap(),
    );
    assert_eq!(
        (override_layer.base_x, override_layer.base_y),
        (-10.0, -20.0)
    );
    assert_eq!(
        (override_layer.anchor_x, override_layer.anchor_y),
        (100.0, 200.0)
    );
}

#[test]
fn preloads_raspberry_cut_image_pieces() {
    let root = std::path::Path::new("dev/unpacked_assets_raspberry");
    if !root.is_dir() {
        return;
    }
    let assets = AssetSource::open(root).unwrap();
    let script = crate::ast::Script::load_source(
        r#"ast={{{"bg",file="zbg_90_1a",path=":bg/"}}},text={},label={}"#,
        "cut-preload-test",
    )
    .unwrap();

    let preload = script_preload_assets(&assets, &script);
    for expected in [
        "image/hd/bg/zbg_90_1a_01.png",
        "image/hd/bg/zbg_90_1a_02.png",
    ] {
        assert!(
            preload.images.iter().any(|path| path == expected),
            "missing {expected}"
        );
    }
}

#[test]
fn preloads_seleob_delayed_message_face_assets() {
    let root = std::path::Path::new("dev/unpacked_assets_seleob");
    if !root.is_dir() {
        return;
    }
    let assets = AssetSource::open(root).unwrap();
    let script = Script::load_source(
        r#"ast={block_00000={{"text"},delay={vl01={{"fg",ch="バアさん",file="baa_noa0200",face="a0015",mode=3,path=":fg/baa/no/"}}},text={ja={{"台詞"}}}}}"#,
        "delayed-portrait-preload-test",
    )
    .unwrap();
    let preload = script_preload_assets(&assets, &script);

    for expected in [
        "image/fg/baa/no/baa_noa0200.png",
        "image/fg/baa/no/a0015.png",
        "image/fg/baa/fa/baa_noa0200.png",
        "image/fg/baa/fa/a0015.png",
    ] {
        assert!(
            preload.images.iter().any(|key| key == expected),
            "missing delayed asset {expected}"
        );
    }
}

#[test]
fn preloads_raspberry_message_portrait_from_dedicated_face_directory() {
    let root = std::path::Path::new("dev/unpacked_assets_raspberry");
    if !root.is_dir() {
        return;
    }
    let assets = AssetSource::open(root).unwrap();
    let script = crate::ast::Script::load_source(
        r#"ast={{{"fg",ch="みなと",file="tmn_z1b0200",face="b0023",mode=1,path=":fg/mina/z1/"}}},text={},label={}"#,
        "portrait-preload-test",
    )
    .unwrap();

    let preload = script_preload_assets(&assets, &script);
    for expected in [
        "image/hd/face/mina/tmn_nob0200.png",
        "image/hd/face/mina/b0023.png",
    ] {
        assert!(
            preload.images.iter().any(|path| path == expected),
            "missing {expected}"
        );
    }
}

#[test]
fn preloads_hamidashi_fa_only_message_portrait_without_stage_probes() {
    let root = std::path::Path::new("dev/unpacked_assets_hamidashi");
    if !root.is_dir() {
        return;
    }
    let assets = AssetSource::open(root).unwrap();
    let script = crate::ast::Script::load_source(
        r#"ast={{{"fg",ch="資正",face="a0002",file="suk_noa0000",head="suk_noa",id=20,mode=1,path=":fg/suk/no/"}}},text={},label={}"#,
        "hamidashi-fa-only-portrait-test",
    )
    .unwrap();

    let preload = script_preload_assets(&assets, &script);

    assert_eq!(
        preload.images,
        [
            "image/fg/suk/fa/a0002.png",
            "image/fg/suk/fa/suk_noa0000.png"
        ]
    );
    assert!(preload.images.iter().all(|path| !path.contains("/suk/no/")));
}

#[test]
fn parses_and_cycles_artemis_full_image_animation() {
    let source = r#"ipt = {
        mode = "anime_full",
        base = { x=0, y=0, w=1280, h=720, ax=640, ay=360, time=100, max=3, loop=-1 },
        {"line21"},
        {"line22"},
        {"line23"},
    }"#;
    let animation = parse_image_animation(source).unwrap();
    assert_eq!((animation.base_x, animation.base_y), (0.0, 0.0));
    assert_eq!((animation.anchor_x, animation.anchor_y), (640.0, 360.0));
    assert_eq!(animation.frames, ["line21", "line22", "line23"]);
    assert!((animation.frame_seconds - 0.1).abs() < f64::EPSILON);

    let command =
        background_command(r#"{{"bg",bx=640,by=360,file="line2",id=8,lv=8,path=":ani/"}}"#);
    let mut layer = background_layer_from_command(&command).unwrap();
    attach_image_animation(&mut layer, &command, animation);
    assert_eq!((layer.base_x, layer.base_y), (0.0, 0.0));
    assert_eq!((layer.anchor_x, layer.anchor_y), (640.0, 360.0));
    layer.animation_started = 10.0;
    assert_eq!(animation_frame_at(&layer, 10.00), "line21");
    assert_eq!(animation_frame_at(&layer, 10.11), "line22");
    assert_eq!(animation_frame_at(&layer, 10.21), "line23");
    assert_eq!(animation_frame_at(&layer, 10.31), "line21");
}

#[test]
fn mode_one_creates_message_portrait_without_stage_layer() {
    let command = foreground_command(
        r#"{{"fg",ch="妃愛",file="hiy_noa0500",face="a0010",id=20,mode=1,path=":fg/hiy/no/"}}"#,
    );
    let mut foregrounds = vec![Layer {
        id: 20,
        character: Some("妃愛".to_owned()),
        position_group: String::new(),
        file: "old_stage_portrait".to_owned(),
        face: None,
        path: ":fg/hiy/no/".to_owned(),
        x: 0.0,
        y: 0.0,
        zoom: 1.0,
        tween: ImageTween::default(),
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
        r#"{{"fg",ch="あすみ",file="asu_z1a0210",face="a0035",head="tmn_z1b",id=9,mode=3,path=":fg/asu/z1/"}}"#,
    );
    let mut foregrounds = Vec::<Layer>::new();
    let mut portraits = HashMap::new();

    apply_foreground_to(&mut foregrounds, &mut portraits, &command);

    assert_eq!(foregrounds.len(), 1);
    assert_eq!(foregrounds[0].file, "asu_z1a0210");
    assert_eq!(foregrounds[0].character.as_deref(), Some("あすみ"));
    assert_eq!(foregrounds[0].position_group, "tmn_z1b");
    let portrait = portraits.get("あすみ").unwrap();
    assert_eq!(portrait.file, "asu_noa0210");
    assert_eq!(portrait.path, ":fa/asu/fa/");
}

#[test]
fn foreground_animation_movement_is_relative_and_zoom_is_absolute() {
    let command = foreground_command(
        r#"{{"fg",ch="ソフィーヤ",file="sof_z1b0900",id=4,mode=3,x=-900,y=-900,zoom=80}}"#,
    );
    let mut foregrounds = Vec::new();
    apply_foreground_to(&mut foregrounds, &mut HashMap::new(), &command);
    let movement = foreground_command(
        r#"{{"fgact",ch="ソフィーヤ",id=4,act="移動",x=700,y=500,zoom=110,time=10000,ease="none"}}"#,
    );

    assert!(apply_foreground_movement_to(
        &mut foregrounds,
        &movement,
        10.0,
        false
    ));
    let start = foreground_layer_transform_at(&foregrounds[0], 10.0);
    assert_eq!((start.0, start.1), (-900.0, -900.0));
    assert!((start.2 - 0.8).abs() < 0.000_001);
    let middle = foreground_layer_transform_at(&foregrounds[0], 15.0);
    assert_eq!((middle.0, middle.1), (-550.0, -650.0));
    assert!((middle.2 - 0.95).abs() < 0.000_001);
    let end = foreground_layer_transform_at(&foregrounds[0], 20.0);
    assert_eq!((end.0, end.1), (-200.0, -400.0));
    assert!((end.2 - 1.1).abs() < 0.000_001);
}

#[test]
fn foreground_type_replacement_does_not_change_composition() {
    let existing = Layer {
        id: 13,
        character: Some("あすみ".to_owned()),
        position_group: String::new(),
        file: "asu_z1a0500".to_owned(),
        face: Some("a0002".to_owned()),
        path: ":fg/asu/z1/".to_owned(),
        x: 0.0,
        y: 0.0,
        zoom: 1.0,
        tween: ImageTween::default(),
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
fn seleob_delay_slots_parse_voice_marker_foreground_changes() {
    let script = Script::load_source(
        r#"ast={block_00000={{"fg",ch="花",file="han_noa0200",face="a0001",mode=1,path=":fg/han/no/"},{"text"},delay={vl02={{"fg",ch="花",file="han_noa0210",face="a0022",mode=1,path=":fg/han/no/"}}},text={vo={{"vo",file="fem_han_00001",ch="han"}},ja={{name={"花"},"台詞",{"rt2"}}}}}}"#,
        "seleob-delay-test",
    )
    .unwrap();

    let line = script.dialogue_for_block(0).unwrap();
    assert_eq!(line.delayed_commands.len(), 1);
    assert_eq!(line.delayed_commands[0].marker, 2);
    let command = &line.delayed_commands[0].commands[0];
    assert_eq!(command.name, "fg");
    assert_eq!(command.string("face"), Some("a0022"));
}

#[test]
fn delayed_mode_one_changes_active_message_face_without_stage_layer() {
    let command = foreground_command(
        r#"{{"fg",ch="花",file="han_noa0210",face="a0022",mode=1,path=":fg/han/no/"}}"#,
    );
    let original = MessagePortrait {
        character: "花".to_owned(),
        file: "han_noa0200".to_owned(),
        face: Some("a0001".to_owned()),
        path: ":fa/han/fa/".to_owned(),
    };
    let mut active = Some(original.clone());
    let mut portraits = HashMap::from([("花".to_owned(), original)]);

    super::runtime::apply_delayed_message_portrait(&mut active, &mut portraits, &command);

    let active = active.unwrap();
    assert_eq!(active.file, "han_noa0210");
    assert_eq!(active.face.as_deref(), Some("a0022"));
    assert_eq!(active.path, ":fa/han/fa/");
}

#[test]
fn foreground_face_replacement_updates_without_composition_change() {
    let original = foreground_command(
        r#"{{"fg",ch="妃愛",file="hiy_z1a0500",face="a0010",id=13,mode=3,path=":fg/hiy/z1/"}}"#,
    );
    let replacement = foreground_command(
        r#"{{"fg",ch="妃愛",file="hiy_z1a0510",face="a0041",id=13,mode=3,path=":fg/hiy/z1/"}}"#,
    );
    let mut scene = empty_scene("bg001");
    let mut portraits = HashMap::new();
    apply_foreground_to(&mut scene.foregrounds, &mut portraits, &original);

    assert!(!foreground_changes_scene_composition(&scene, &replacement));
    apply_foreground_to(&mut scene.foregrounds, &mut portraits, &replacement);

    assert_eq!(scene.foregrounds.len(), 1);
    assert_eq!(scene.foregrounds[0].file, "hiy_z1a0510");
    assert_eq!(scene.foregrounds[0].face.as_deref(), Some("a0041"));
    assert_eq!(portraits["妃愛"].file, "hiy_noa0510");
    assert_eq!(portraits["妃愛"].face.as_deref(), Some("a0041"));
}

#[test]
fn framed_foreground_face_replacement_is_not_a_composition_change() {
    let replacement = foreground_command(
        r#"{{"fg",ch="妃愛",file="hiy_z1a0510",face="a0041",id=13,mode=3,path=":fg/hiy/z1/"}}"#,
    );
    let mut scene = empty_scene("bg001");
    scene.framed_foregrounds.push(FramedForeground {
        frame: "frame_ctr".to_owned(),
        character: Some("妃愛".to_owned()),
        background_file: "frame_bg".to_owned(),
        background_path: ":fgf/".to_owned(),
        foreground: Some(Layer {
            id: 13,
            character: Some("妃愛".to_owned()),
            position_group: String::new(),
            file: "hiy_z1a0500".to_owned(),
            face: Some("a0010".to_owned()),
            path: ":fg/hiy/z1/".to_owned(),
            x: 0.0,
            y: 0.0,
            zoom: 1.0,
            tween: ImageTween::default(),
        }),
        started: 0.0,
        duration: 0.25,
        entry_x: 0.0,
        entry_y: 0.0,
        frame_x: 0.0,
        frame_y: 0.0,
        center_x: 960.0,
        center_y: 360.0,
        configured_center_x: 960.0,
        configured_center_y: 360.0,
    });

    assert!(!foreground_changes_scene_composition(&scene, &replacement));
}

#[test]
fn framed_foreground_matches_native_frame_mapping_and_lifecycle() {
    let config = GameConfig::from_table_source(
        r#"init={fg_fade=250,system={game_width=1280,game_height=720}}
        csv={fgframe={frame_ctr={lv=10,id=2,fx=960,fy=360},["出左"]={x=80}}}"#,
        "frame table",
    )
    .unwrap();
    let open = framed_foreground_command(
        r#"{{"fgf",frame="frame_ctr",ch="妃愛",disp="出左",bgpx=":bg/",bg="bg005_c",mode=3}}"#,
    );
    let mut frames = Vec::<FramedForeground>::new();
    let mut foregrounds = Vec::new();
    assert!(apply_framed_foreground_to(
        &config,
        &mut frames,
        &mut foregrounds,
        &open,
        10.0
    ));
    assert_eq!((frames[0].center_x, frames[0].center_y), (960.0, 360.0));
    assert_eq!(frames[0].background_file, "bg005_c");
    assert_eq!(framed_foreground_offset(&frames[0], 10.0), vec2(80.0, 0.0));
    assert_eq!(framed_foreground_offset(&frames[0], 10.25), vec2(0.0, 0.0));

    apply_foreground_to(
        &mut foregrounds,
        &mut HashMap::new(),
        &foreground_command(
            r#"{{"fg",ch="妃愛",file="hiy_z1a0510",face="a0003",id=23,mode=3,path=":fg/hiy/z1/",x=0}}"#,
        ),
    );
    assert!(attach_foreground_to_frame(
        &mut frames,
        &mut foregrounds,
        "妃愛",
        640.0
    ));
    assert!(foregrounds.is_empty());
    assert_eq!(frames[0].foreground.as_ref().unwrap().x, 320.0);

    let close = framed_foreground_command(r#"{{"fgf",frame="frame_ctr",disp="消右",mode=-1}}"#);
    assert!(apply_framed_foreground_to(
        &config,
        &mut frames,
        &mut foregrounds,
        &close,
        11.0
    ));
    assert!(frames.is_empty());
}

#[test]
fn framed_foreground_base_coordinates_override_table_center() {
    let config = GameConfig::from_table_source(
        r#"init={fg_fade=250,system={game_width=1280,game_height=720}}
        csv={fgframe={float_char={lv=10,fx=200,fy=300,x=0,y=100},["出上"]={y=120}}}"#,
        "seleob frame table",
    )
    .unwrap();
    let command = framed_foreground_command(
        r#"{{"fgf",frame="float_char",ch="ファイブ",disp="出上",basex=640,mode=3}}"#,
    );
    let mut frames = Vec::<FramedForeground>::new();
    let mut foregrounds = Vec::new();
    assert!(apply_framed_foreground_to(
        &config,
        &mut frames,
        &mut foregrounds,
        &command,
        0.0
    ));
    assert_eq!((frames[0].center_x, frames[0].center_y), (640.0, 300.0));
    assert_eq!(
        (frames[0].configured_center_x, frames[0].configured_center_y),
        (200.0, 300.0)
    );
    assert_eq!((frames[0].frame_x, frames[0].frame_y), (0.0, 100.0));
    assert_eq!(
        framed_foreground_offset(&frames[0], 0.0),
        vec2(440.0, 220.0)
    );
    assert_eq!(
        framed_foreground_offset(&frames[0], 0.25),
        vec2(440.0, 100.0)
    );

    apply_foreground_to(
        &mut foregrounds,
        &mut HashMap::new(),
        &foreground_command(
            r#"{{"fg",ch="ファイブ",file="fiv_noa0200",x=-50,y=-150,id=21,mode=3}}"#,
        ),
    );
    assert!(attach_foreground_to_frame(
        &mut frames,
        &mut foregrounds,
        "ファイブ",
        640.0
    ));
    assert_eq!(frames[0].foreground.as_ref().unwrap().x, -490.0);

    let vertical_override = framed_foreground_command(
        r#"{{"fgf",frame="float_char",ch="ファイブ",basex=220,basey=50,mode=3}}"#,
    );
    let frame = framed_foreground_from_command(&config, &vertical_override, 0.0).unwrap();
    assert_eq!((frame.center_x, frame.center_y), (220.0, 50.0));
    assert_eq!(framed_foreground_offset(&frame, 0.25), vec2(20.0, -150.0));
}

#[test]
fn framed_foreground_uses_table_defaults_and_rejects_unknown_frames() {
    let config = GameConfig::from_table_source(
        r#"init={fg_fade=400,system={game_width=1920,game_height=1080}}
        csv={fgframe={frame_rtss={lv=10,id=2,fx=1120,fy=360},["出上"]={y=80}}}"#,
        "Hamidashi frame table",
    )
    .unwrap();
    let command = framed_foreground_command(
        r#"{{"fgf",frame="frame_rtss",ch="詩乃",disp="出上",bg="black",mode=3}}"#,
    );
    let frame = framed_foreground_from_command(&config, &command, 3.0).unwrap();
    assert_eq!((frame.center_x, frame.center_y), (1120.0, 360.0));
    assert_eq!(frame.background_path, ":bg/");
    assert_eq!(frame.duration, 0.4);
    assert_eq!((frame.entry_x, frame.entry_y), (0.0, 80.0));
    assert_eq!(framed_foreground_offset(&frame, 3.0), vec2(0.0, 80.0));
    assert!(
        framed_foreground_from_command(
            &config,
            &framed_foreground_command(r#"{{"fgf",frame="unknown",mode=3}}"#),
            0.0
        )
        .is_none()
    );
}

#[test]
fn converts_message_portrait_assets_like_artemis() {
    assert_eq!(message_portrait_file("hiy_noa0500"), "hiy_noa0500");
    assert_eq!(message_portrait_file("asu_z1a0210"), "asu_noa0210");
    assert_eq!(message_portrait_file("tak_bcb0000"), "tak_nob0000");
    assert_eq!(message_portrait_path(":fg/hiy/no/"), ":fa/hiy/fa/");
    assert_eq!(message_portrait_path(":fg/asu/z1/"), ":fa/asu/fa/");
    assert_eq!(message_portrait_path(":fg/aki/bc/"), ":fa/aki/fa/");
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
fn foreground_animation_timings_match_native_tween_sequences() {
    assert_eq!(foreground_animation_defaults("おじぎ"), Some((600.0, 20.0)));
    assert_eq!(foreground_animation_defaults("あくび"), Some((800.0, 12.0)));
    assert_eq!(
        foreground_animation_defaults("ドッキリ"),
        Some((80.0, 110.0))
    );
    assert_eq!(foreground_animation_duration("びっくり", 120.0), 240.0);
    assert_eq!(foreground_animation_duration("ドッキリ", 100.0), 200.0);
    assert_eq!(foreground_animation_duration("あくび", 800.0), 3_200.0);
    assert_eq!(foreground_animation_duration("おじぎ", 600.0), 1_500.0);
    assert_eq!(foreground_animation_duration("うなづく", 120.0), 240.0);
    assert_eq!(foreground_animation_duration("うんうん", 100.0), 400.0);
    assert_eq!(foreground_animation_duration("いいえ", 120.0), 480.0);
    assert_eq!(
        foreground_animation_defaults("ゆらゆら"),
        Some((400.0, 4.0))
    );
    assert_eq!(foreground_animation_duration("ゆらゆら", 400.0), 1_600.0);
    assert_eq!(foreground_animation_defaults("ud"), Some((120.0, 10.0)));
    assert_eq!(foreground_animation_duration("ud", 1_000.0), 2_000.0);
    assert_eq!(foreground_animation_defaults("rlr"), Some((120.0, 12.0)));
    assert_eq!(foreground_animation_duration("rlr", 1_000.0), 4_000.0);
    assert_eq!(foreground_animation_defaults("浮遊"), Some((120.0, 10.0)));
    assert_eq!(foreground_animation_duration("浮遊", 30.0), 120.0);
    assert_eq!(foreground_animation_defaults("振動右"), Some((400.0, 10.0)));
    assert_eq!(foreground_animation_duration("振動右", 50.0), 100.0);
    assert_eq!(foreground_animation_duration("縦揺れ", 50.0), 450.0);
    assert_eq!(foreground_animation_defaults("停止"), None);
}

#[test]
fn foreground_animation_offsets_follow_native_keyframes() {
    let animation = |action: &str, duration: f64, size: f32| LayerAnimation {
        id: 13,
        action: action.to_owned(),
        started: 10.0,
        duration,
        cycle_duration: duration,
        size,
    };

    let surprise = animation("びっくり", 0.24, 15.0);
    assert_eq!(layer_animation_offset(&surprise, 10.0).y, 0.0);
    assert_eq!(layer_animation_offset(&surprise, 10.12).y, -15.0);
    assert_eq!(layer_animation_offset(&surprise, 10.24).y, 0.0);

    let startled = animation("ドッキリ", 0.2, 110.0);
    assert_eq!(layer_animation_offset(&startled, 10.1), vec2(0.0, 0.0));
    assert_eq!(layer_animation_zoom(&startled, 10.0), 1.0);
    assert!((layer_animation_zoom(&startled, 10.1) - 1.1).abs() < f32::EPSILON);
    assert_eq!(layer_animation_zoom(&startled, 10.2), 1.0);

    let yawn = animation("あくび", 3.2, 12.0);
    assert_eq!(layer_animation_offset(&yawn, 10.8).y, -12.0);
    assert_eq!(layer_animation_offset(&yawn, 12.4).y, -18.0);
    assert_eq!(layer_animation_offset(&yawn, 13.2).y, 0.0);

    let bow = animation("おじぎ", 1.5, 20.0);
    assert_eq!(layer_animation_offset(&bow, 10.6).y, 20.0);
    assert_eq!(layer_animation_offset(&bow, 11.5).y, 0.0);

    let denial = animation("いいえ", 0.48, 12.0);
    assert_eq!(layer_animation_offset(&denial, 10.12).x, -12.0);
    assert_eq!(layer_animation_offset(&denial, 10.24).x, 12.0);
    assert_eq!(layer_animation_offset(&denial, 10.48).x, 0.0);

    let sway = animation("ゆらゆら", 1.6, 4.0);
    assert_eq!(layer_animation_offset(&sway, 10.4).x, -4.0);
    assert_eq!(layer_animation_offset(&sway, 10.8).x, 4.0);
    assert_eq!(layer_animation_offset(&sway, 11.6).x, 0.0);

    let up_down = animation("ud", 2.0, 10.0);
    assert_eq!(layer_animation_offset(&up_down, 10.0), vec2(0.0, 0.0));
    assert_eq!(layer_animation_offset(&up_down, 11.0).y, -10.0);
    assert_eq!(layer_animation_offset(&up_down, 12.0), vec2(0.0, 0.0));

    let right_left_right = animation("rlr", 4.0, 12.0);
    assert_eq!(
        layer_animation_offset(&right_left_right, 10.0),
        vec2(0.0, 0.0)
    );
    assert_eq!(layer_animation_offset(&right_left_right, 11.0).x, 12.0);
    assert_eq!(layer_animation_offset(&right_left_right, 12.0).x, -12.0);
    assert_eq!(layer_animation_offset(&right_left_right, 13.0).x, 12.0);
    assert_eq!(
        layer_animation_offset(&right_left_right, 14.0),
        vec2(0.0, 0.0)
    );

    let repeated_down = LayerAnimation {
        id: 8,
        action: "振動下".to_owned(),
        started: 10.0,
        duration: f64::INFINITY,
        cycle_duration: 0.4,
        size: 15.0,
    };
    assert_eq!(layer_animation_offset(&repeated_down, 10.2).y, 15.0);
    assert_eq!(layer_animation_offset(&repeated_down, 10.4).y, 0.0);
    assert_eq!(layer_animation_offset(&repeated_down, 10.6).y, 15.0);

    let floating_horizontal = LayerAnimation {
        id: 4,
        action: "浮遊横".to_owned(),
        started: 10.0,
        duration: f64::INFINITY,
        cycle_duration: 0.4,
        size: -2.0,
    };
    assert_eq!(layer_animation_offset(&floating_horizontal, 10.1).x, -2.0);
    assert_eq!(layer_animation_offset(&floating_horizontal, 10.2).x, 2.0);

    let henpri_floating = LayerAnimation {
        id: 9,
        action: "浮遊".to_owned(),
        started: 10.0,
        duration: 0.6,
        cycle_duration: 0.12,
        size: 25.0,
    };
    assert_eq!(
        layer_animation_offset(&henpri_floating, 10.0),
        vec2(0.0, 0.0)
    );
    assert_eq!(layer_animation_offset(&henpri_floating, 10.06).y, -25.0);
    assert_eq!(
        layer_animation_offset(&henpri_floating, 10.12),
        vec2(0.0, 0.0)
    );

    let henpri_vibrate_right = LayerAnimation {
        id: 11,
        action: "振動右".to_owned(),
        started: 10.0,
        duration: 0.1,
        cycle_duration: 0.1,
        size: 30.0,
    };
    assert_eq!(
        layer_animation_offset(&henpri_vibrate_right, 10.0),
        vec2(0.0, 0.0)
    );
    assert_eq!(
        layer_animation_offset(&henpri_vibrate_right, 10.05),
        vec2(30.0, 0.0)
    );
    assert_eq!(
        layer_animation_offset(&henpri_vibrate_right, 10.1),
        vec2(0.0, 0.0)
    );
}

#[test]
fn scene_commands_follow_native_unlock_modes() {
    let command = |mode: Option<&str>, file: Option<&str>| {
        let mut arguments = Table::default();
        if let Some(mode) = mode {
            arguments
                .fields
                .insert("mode".to_owned(), Value::String(mode.to_owned()));
        }
        if let Some(file) = file {
            arguments
                .fields
                .insert("file".to_owned(), Value::String(file.to_owned()));
        }
        Command {
            name: "scene".to_owned(),
            arguments,
        }
    };

    assert_eq!(
        scene_unlock_name(&command(None, Some("scene10"))),
        Ok(Some("scene10"))
    );
    assert_eq!(
        scene_unlock_name(&command(Some("end"), Some("scene13"))),
        Ok(Some("scene13"))
    );
    assert_eq!(scene_unlock_name(&command(Some("start"), None)), Ok(None));
    assert_eq!(scene_unlock_name(&command(Some("del"), None)), Ok(None));
    assert_eq!(scene_unlock_name(&command(Some("unknown"), None)), Err(()));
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
    assert!(evaluate_flag_expression(&mut flags, "g.asu=1"));
    assert!(!evaluate_flag_expression(&mut flags, "s.windows=0"));
    assert_eq!(flags.get("f.hiy"), Some(&2.0));
    assert_eq!(flags.get("f.kyo22"), Some(&1.0));
    assert_eq!(flags.get("g.asu"), Some(&1.0));
    assert!(!evaluate_flag_expression(&mut flags, "danger()"));
    assert!(!evaluate_flag_expression(&mut flags, "f.=1"));
}

#[test]
fn evaluates_artemis_route_conditions() {
    let flags = HashMap::from([
        ("f.hiy".to_owned(), 1.0),
        ("f.kan".to_owned(), 2.0),
        ("f.select_kyotu_25".to_owned(), 1.0),
        ("s.windows".to_owned(), 1.0),
        ("s.android".to_owned(), 0.0),
    ]);

    assert!(evaluate_flag_condition(&flags, "f.hiy>=1"));
    assert!(evaluate_flag_condition(
        &flags,
        "f.kan>=2&&f.select_kyotu_25==1"
    ));
    assert!(evaluate_flag_condition(&flags, "f.missing==0"));
    assert!(evaluate_flag_condition(&flags, "s.windows==1"));
    assert!(evaluate_flag_condition(&flags, "s.android==0"));
    assert!(evaluate_flag_condition(&flags, "s.trial==0"));
    assert!(evaluate_flag_condition(&flags, "f.hiy==3||f.kan>=2"));
    assert!(!evaluate_flag_condition(&flags, "f.hiy==3"));
    assert!(!evaluate_flag_condition(&flags, "danger()"));
}

fn test_choice(
    number: usize,
    expression: Option<&str>,
    file: Option<&str>,
    label: Option<&str>,
) -> Choice {
    Choice {
        text: format!("choice {number}"),
        target_file: file.map(str::to_owned),
        target_label: label.map(str::to_owned),
        expression: expression.map(str::to_owned),
        condition: None,
        number,
    }
}

#[test]
fn raspberry_direct_choice_text_is_used_as_the_visible_caption() {
    let choice_command = |source: &str| {
        let root = parse_document(source).unwrap();
        Command {
            name: "select".to_owned(),
            arguments: match &root.array[0] {
                Value::Table(table) => table.clone(),
                _ => panic!("expected command table"),
            },
        }
    };
    let direct = choice_command(r#"{{"select",label="min1",text="うっちゃる"}}"#);
    let localized = choice_command(r#"{{"select",label="select01",text="select"}}"#);

    assert!(direct.is_choice_option());
    assert_eq!(
        choice_option_caption(&direct, "localized fallback".to_owned()),
        "うっちゃる"
    );
    assert_eq!(
        choice_option_caption(&localized, "ローカライズ済み".to_owned()),
        "ローカライズ済み"
    );
}

#[test]
fn raspberry_external_map_choices_follow_native_progress_flags() {
    let initial = external_map_content(&HashMap::new()).0;
    assert_eq!(initial.len(), 4);
    assert_eq!(initial[0].text, "瑠莉");
    assert_eq!(initial[0].target_file.as_deref(), Some("瑠莉-01"));
    assert_eq!(initial[0].expression.as_deref(), Some("f.ruri=1"));
    assert_eq!(initial[3].target_file.as_deref(), Some("みなと-01"));

    let progressed = external_map_content(&HashMap::from([
        ("f.ruri".to_owned(), 1.0),
        ("f.miko".to_owned(), 2.0),
        ("f.yuu_".to_owned(), -1.0),
    ]))
    .0;
    assert_eq!(progressed.len(), 3);
    assert_eq!(progressed[0].target_file.as_deref(), Some("瑠莉-02"));
    assert_eq!(progressed[0].expression.as_deref(), Some("f.ruri=2"));
    assert_eq!(progressed[1].target_file.as_deref(), Some("美琴-04"));
    assert_eq!(progressed[1].expression.as_deref(), Some("f.miko=-1"));
    assert_eq!(progressed[2].text, "みなと");
    assert_eq!(progressed[2].number, 3);
}

#[test]
fn raspberry_external_map_button_clips_use_native_vertical_states() {
    assert_eq!(external_map_button_source_y(true, false), 0.0);
    assert_eq!(external_map_button_source_y(true, true), 88.0);
    assert_eq!(external_map_button_source_y(false, false), 176.0);
    assert_eq!(external_map_button_source_y(false, true), 176.0);
}

#[test]
fn raspberry_external_map_markers_follow_native_eight_location_table() {
    let (_, initial) = external_map_content(&HashMap::new());
    assert_eq!(
        initial
            .iter()
            .map(|marker| (marker.route_index, marker.location))
            .collect::<Vec<_>>(),
        [(0, 1), (1, 2), (2, 4), (3, 8)]
    );

    let (_, progressed) = external_map_content(&HashMap::from([
        ("f.ruri".to_owned(), 2.0),
        ("f.miko".to_owned(), 1.0),
        ("f.yuu_".to_owned(), 2.0),
        ("f.mina".to_owned(), 1.0),
    ]));
    assert_eq!(
        progressed
            .iter()
            .map(|marker| (marker.route_index, marker.location))
            .collect::<Vec<_>>(),
        [(0, 5), (1, 6), (2, 3), (3, 8)]
    );
}

#[test]
fn raspberry_external_map_keyboard_focus_uses_native_location_links() {
    let markers = [
        ExternalMapMarker {
            choice_index: 0,
            route_index: 0,
            location: 1,
        },
        ExternalMapMarker {
            choice_index: 1,
            route_index: 1,
            location: 2,
        },
        ExternalMapMarker {
            choice_index: 2,
            route_index: 2,
            location: 4,
        },
        ExternalMapMarker {
            choice_index: 3,
            route_index: 3,
            location: 8,
        },
    ];
    assert_eq!(move_external_map_focus(None, &markers, 1), Some(2));
    assert_eq!(move_external_map_focus(Some(2), &markers, 1), Some(1));
    assert_eq!(move_external_map_focus(Some(1), &markers, -1), Some(2));
    assert_eq!(move_external_map_focus(Some(0), &markers, -1), Some(3));
    assert_eq!(move_external_map_focus(None, &[], 1), None);
}

#[test]
fn raspberry_external_map_ends_after_all_routes_are_exhausted() {
    let flags = HashMap::from([
        ("f.ruri".to_owned(), -1.0),
        ("f.miko".to_owned(), -1.0),
        ("f.yuu_".to_owned(), -1.0),
        ("f.mina".to_owned(), -1.0),
    ]);

    assert!(external_map_content(&flags).0.is_empty());
}

#[test]
fn nine_h_scene_auto_selects_follow_finish01_boundaries() {
    let corpus = [
        ("あすみhシーン01.ast", "select_03h_01"),
        ("あすみhシーン02_01.ast", "select_03h_02_01"),
        ("あすみhシーン02_02.ast", "select_03h_02_02"),
        ("あすみhシーン03.ast", "select_03h_03"),
        ("妃愛hシーン04.ast", "select_01_04"),
        ("妃愛hシーン06.ast", "select_01h_06"),
        ("華乃hシーン03.ast", "tes"),
        ("華乃hシーン05.ast", "select_05h"),
        ("詩桜hシーン04.ast", "select_04h_04"),
    ];
    let choices = [
        test_choice(1, None, None, Some("label01")),
        test_choice(2, None, None, Some("label02")),
    ];

    for (script, select_name) in corpus {
        for (finish01, expected_number) in [(0, Some(1)), (1, Some(2)), (2, None)] {
            let actual_number = auto_choice_number(Some(1), finish01);
            assert_eq!(
                actual_number, expected_number,
                "{script} select={select_name} finish01={finish01}"
            );
            assert_eq!(
                actual_number
                    .and_then(|number| choice_by_number(&choices, number))
                    .map(|choice| choice.number),
                expected_number,
                "{script} select={select_name} must map to its original choice number"
            );
        }
    }
}

#[test]
fn non_auto_and_unknown_auto_modes_always_wait_for_manual_selection() {
    for auto in [None, Some(0), Some(2)] {
        for finish01 in 0..=2 {
            assert_eq!(auto_choice_number(auto, finish01), None);
        }
    }
}

#[test]
fn choice_focus_starts_empty_and_moves_in_native_direction() {
    assert_eq!(move_choice_focus(None, 3, -1), Some(2));
    assert_eq!(move_choice_focus(None, 3, 1), Some(0));
    assert_eq!(move_choice_focus(Some(1), 3, -1), Some(0));
    assert_eq!(move_choice_focus(Some(1), 3, 1), Some(2));
}

#[test]
fn choice_focus_wraps_at_both_edges_and_handles_no_choices() {
    assert_eq!(move_choice_focus(Some(0), 3, -1), Some(2));
    assert_eq!(move_choice_focus(Some(2), 3, 1), Some(0));
    assert_eq!(move_choice_focus(None, 0, 1), None);
    assert_eq!(move_choice_focus(Some(4), 3, 0), None);
}

#[test]
fn focused_choice_confirmation_resolves_file_label_and_number_destinations() {
    let choices = [
        test_choice(1, None, Some("next.ast"), Some("entry")),
        test_choice(2, None, None, Some("local")),
        test_choice(3, None, None, None),
    ];
    let expected = [
        ChoiceDestination::Script {
            file: "next.ast".to_owned(),
            label: Some("entry".to_owned()),
        },
        ChoiceDestination::Label("local".to_owned()),
        ChoiceDestination::Number(3),
    ];

    for (focus, destination) in expected.into_iter().enumerate() {
        let selected = choices.get(focus).expect("focused choice must exist");
        assert_eq!(resolve_choice(selected).destination, destination);
    }
}

#[test]
fn manual_and_auto_choices_share_expression_and_jump_resolution() {
    let cases = [
        (
            test_choice(1, Some("f.route=1"), Some("next.ast"), Some("label01")),
            ChoiceResolution {
                expression: Some("f.route=1".to_owned()),
                destination: ChoiceDestination::Script {
                    file: "next.ast".to_owned(),
                    label: Some("label01".to_owned()),
                },
            },
        ),
        (
            test_choice(2, Some("f.route=2"), None, Some("label02")),
            ChoiceResolution {
                expression: Some("f.route=2".to_owned()),
                destination: ChoiceDestination::Label("label02".to_owned()),
            },
        ),
        (
            test_choice(2, Some("f.route=2"), None, None),
            ChoiceResolution {
                expression: Some("f.route=2".to_owned()),
                destination: ChoiceDestination::Number(2),
            },
        ),
    ];

    for (choice, expected) in cases {
        let manual_resolution = resolve_choice(&choice);
        let auto_resolution = choice_by_number(std::slice::from_ref(&choice), choice.number)
            .map(|selected| resolve_choice(&selected))
            .unwrap();
        let mut manual_flags = HashMap::new();
        let mut auto_flags = HashMap::new();
        assert!(
            manual_resolution
                .expression
                .as_deref()
                .is_some_and(|expression| evaluate_flag_expression(&mut manual_flags, expression))
        );
        assert!(
            auto_resolution
                .expression
                .as_deref()
                .is_some_and(|expression| evaluate_flag_expression(&mut auto_flags, expression))
        );

        assert_eq!(manual_resolution, expected);
        assert_eq!(auto_resolution, expected);
        assert_eq!(manual_flags, auto_flags);
    }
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
    let root = std::path::Path::new("root.pfs");
    if !root.is_file() {
        return;
    }
    let assets = AssetSource::open(root).unwrap();
    let script = crate::ast::Script::load_source(
            r#"ast={{{"bg",file="bg001",path=":bg/"},{"fgf",frame="frame_ctr",ch="妃愛",bg="bg005_c",bgpx=":bg/",mode=3},{"fg",file="hiy_noa0500",face="a0010",path=":fg/hiy/no/",mode=3},{"bgm",file="bgm01"},{"se",file="se01"}}},text={},label={}"#,
            "preload-test",
        )
        .unwrap();

    let preload = script_preload_assets(&assets, &script);
    assert!(preload.images.iter().all(|path| assets.contains(path)));
    assert!(
        preload
            .images
            .iter()
            .any(|path| path == "image/bg/bg005_c.png")
    );
    assert!(
        preload
            .images
            .iter()
            .any(|path| path == "image/mask/frame_ctr.png")
    );
    assert!(
        preload
            .images
            .iter()
            .any(|path| path == "image/sys/frame_ctr.png")
    );
    assert!(preload.sounds.iter().all(|path| assets.contains(path)));
}

#[test]
fn collects_raspberry_brand_logo_images_from_table_ui_layout() {
    let root = std::path::Path::new("dev/unpacked_assets_raspberry");
    if !root.is_dir() {
        return;
    }
    let assets = AssetSource::open(root).unwrap();
    let script = crate::engine::script::load_script(&assets, "brandlogo").unwrap();

    let preload = script_preload_assets(&assets, &script);

    for expected in [
        "pc/uija/sys_warning_bg.png",
        "pc/uija/sys_warning_bgtr.png",
        "pc/uija/logo01.png",
        "pc/uija/logo02.png",
    ] {
        assert!(
            preload.images.iter().any(|path| path == expected),
            "missing {expected}"
        );
    }
    for voice in [
        "sound/ogg/sysse/vo/sys_rur_0001.ogg",
        "sound/ogg/sysse/vo/sys_mik_0001.ogg",
        "sound/ogg/sysse/vo/sys_you_0001.ogg",
        "sound/ogg/sysse/vo/sys_min_0001.ogg",
    ] {
        assert!(
            !preload.sounds.iter().any(|path| path == voice),
            "system voice must be loaded on demand: {voice}"
        );
    }
    assert!(preload.images.iter().all(|path| assets.contains(path)));
    assert!(preload.sounds.iter().all(|path| assets.contains(path)));
}

#[test]
fn resolves_opening_movie_alias_from_selected_games_movie_directory() {
    let root = std::env::temp_dir().join(format!(
        "artemis-movie-path-test-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let assets_root = root.join("dev/unpacked_assets_sample");
    let game_root = root.join("gamepfs/sample");
    let movie_path = game_root.join("movie/mb/omt2rs7.mp4");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&assets_root).unwrap();
    std::fs::create_dir_all(movie_path.parent().unwrap()).unwrap();
    std::fs::write(&movie_path, []).unwrap();
    let assets = AssetSource::open_with_external_root(&assets_root, game_root).unwrap();

    assert_eq!(resolve_movie_path(&assets, "op").unwrap(), movie_path);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn resolves_raspberry_movie_from_table_layout() {
    let root = std::env::temp_dir().join(format!(
        "artemis-raspberry-movie-path-test-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let assets_root = root.join("dev/unpacked_assets_raspberry");
    let table_path = assets_root.join("system/table/list_windows.tbl");
    let game_root = root.join("gamepfs/raspberry");
    let movie_path = game_root.join("movie/trial.wmv");
    let ogv_movie_path = game_root.join("movie/trial.ogv");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(table_path.parent().unwrap()).unwrap();
    std::fs::create_dir_all(movie_path.parent().unwrap()).unwrap();
    std::fs::write(
        &table_path,
        r#"init={system={movie_path="movie/",movie_ext=".wmv"}}"#,
    )
    .unwrap();
    std::fs::write(&movie_path, []).unwrap();
    std::fs::write(&ogv_movie_path, []).unwrap();
    let assets = AssetSource::open_with_external_root(&assets_root, game_root).unwrap();

    assert_eq!(resolve_movie_path(&assets, "trial").unwrap(), movie_path);
    assert_eq!(
        resolve_movie_path_with_extension(&assets, "trial", Some("ogv")).unwrap(),
        ogv_movie_path
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn resolves_real_totsu_opening_movie_from_native_alias() {
    let assets_root = std::path::Path::new("dev/unpacked_assets_totsu");
    let game_root = std::path::Path::new("gamepfs/totsu");
    let movie_path = game_root.join("movie/o4p6jwsag.dat");
    if !assets_root.is_dir() || !movie_path.is_file() {
        return;
    }

    let assets = AssetSource::open_with_external_root(assets_root, game_root.to_owned()).unwrap();

    assert_eq!(assets.config().movie_file("op"), "o4p6jwsag");
    assert_eq!(resolve_movie_path(&assets, "op").unwrap(), movie_path);
}

#[test]
fn resolves_real_staff_composites_for_raspberry_and_hamidashi() {
    let raspberry_root = std::path::Path::new("dev/unpacked_assets_raspberry");
    let hamidashi_root = std::path::Path::new("dev/unpacked_assets_hamidashi");
    if !raspberry_root.is_dir() || !hamidashi_root.is_dir() {
        return;
    }

    let raspberry = AssetSource::open(raspberry_root).unwrap();
    let raspberry_base = staff_image_base(raspberry.config(), "ja");
    assert_eq!(raspberry_base, "image/hd/staff");
    let raspberry_z01 = staff_image_composite(&raspberry, &raspberry_base, "z01_tx").unwrap();
    let raspberry_z03 = staff_image_composite(&raspberry, &raspberry_base, "z03_tx").unwrap();
    assert_eq!(
        (raspberry_z01.height, raspberry_z01.parts.len()),
        (13020.0, 7)
    );
    assert_eq!(
        (raspberry_z03.height, raspberry_z03.parts.len()),
        (12900.0, 7)
    );
    assert_eq!(raspberry_z01.parts[1].y, 2048.0);

    let hamidashi = AssetSource::open(hamidashi_root).unwrap();
    let hamidashi_base = staff_image_base(hamidashi.config(), "ja");
    assert_eq!(hamidashi_base, "image/staff/ja");
    let hamidashi_background =
        staff_image_composite(&hamidashi, &hamidashi_base, "hiy_bg").unwrap();
    let hamidashi_text = staff_image_composite(&hamidashi, &hamidashi_base, "hiy_tx").unwrap();
    assert_eq!(
        (
            hamidashi_background.height,
            hamidashi_background.parts.len()
        ),
        (6774.0, 2)
    );
    assert_eq!(
        (hamidashi_text.height, hamidashi_text.parts.len()),
        (12548.0, 4)
    );
    assert_eq!(hamidashi_text.parts[1].y, 4096.0);
}

#[test]
fn reads_staff_roll_timing_from_sli_labels() {
    let root = std::path::Path::new("root.pfs");
    if root.is_file() {
        let assets = AssetSource::open(root).unwrap();
        let duration = staff_roll_duration(&assets, "bgm_hiy").unwrap();
        assert!(duration > 240.0 && duration < 250.0);
    }
}

fn test_bgm(track: &str, key: &str, gain: f32) -> BgmPlayback {
    BgmPlayback {
        logical_track: track.to_owned(),
        active_key: key.to_owned(),
        continuation: None,
        continue_at: None,
        loop_continuation: false,
        gain,
        pan: 0.0,
        tween: None,
    }
}

#[test]
fn same_bgm_update_preserves_playback_position_and_tweens_gain() {
    let mut playback = test_bgm("bgm98", "sound/bgm/bgm98.ogg", 1.0);
    let active_key = playback.active_key.clone();

    playback.update_same_track(0.25, Some(-0.5), 1_500.0, 10.0);

    assert_eq!(playback.active_key, active_key);
    assert_eq!(playback.pan, -0.5);
    assert!((playback.gain_at(10.75) - 0.625).abs() < f32::EPSILON);
    assert_eq!(playback.gain_at(11.5), 0.25);
}

#[test]
fn three_second_bgm_stop_keeps_playback_until_fade_completion() {
    let mut playback = test_bgm("bgm01", "sound/bgm/bgm01.ogg", 0.8);
    playback.tween_gain(0.0, 3_000.0, 20.0, true);
    let tween = playback.tween.unwrap();

    assert!(!tween.is_complete(22.999));
    assert!(playback.gain_at(22.0) > 0.0);
    assert!(tween.is_complete(23.0));
    assert_eq!(playback.gain_at(23.0), 0.0);
    assert!(tween.stop_when_complete);
}

#[test]
fn crossfade_tracks_old_and_new_gain_in_parallel() {
    let mut old = test_bgm("bgm98", "sound/bgm/bgm98.ogg", 0.25);
    let mut new = test_bgm("bgm26", "sound/bgm/bgm26.ogg", 0.0);
    old.tween_gain(0.0, 1_000.0, 30.0, true);
    new.tween_gain(0.25, 1_000.0, 30.0, false);

    assert!((old.gain_at(30.5) - 0.125).abs() < f32::EPSILON);
    assert!((new.gain_at(30.5) - 0.125).abs() < f32::EPSILON);
    assert!(old.tween.unwrap().is_complete(31.0));
    assert!(!new.tween.unwrap().stop_when_complete);
}

#[test]
fn intro_to_loop_continuation_preserves_active_fade_state() {
    let mut playback = test_bgm("bgm_split", "sound/bgm/bgm_split_a.ogg", 0.0);
    playback.continuation = Some("sound/bgm/bgm_split_b.ogg".to_owned());
    playback.continue_at = Some(41.0);
    playback.loop_continuation = true;
    playback.tween_gain(1.0, 1_500.0, 40.0, false);
    let gain_at_transition = playback.gain_at(41.0);

    assert!(playback.take_continuation_if_due(40.999).is_none());
    playback.active_key = playback.take_continuation_if_due(41.0).unwrap();

    assert_eq!(playback.active_key, "sound/bgm/bgm_split_b.ogg");
    assert_eq!(playback.gain_at(41.0), gain_at_transition);
    assert_eq!(playback.gain_at(41.5), 1.0);
}

fn test_effect(id: i64, gain: f32) -> (i64, EffectPlayback) {
    (
        id,
        EffectPlayback {
            logical_file: format!("se{id}"),
            active_key: format!("sound/se/se{id}.ogg"),
            gain,
            tween: None,
            continued: false,
        },
    )
}

#[test]
fn half_second_audio_stop_keeps_state_until_fade_endpoint() {
    let (_, mut playback) = test_effect(1, 0.8);
    playback.tween_gain(0.0, 500.0, 10.0, true);
    let tween = playback.tween.unwrap();

    assert!((playback.gain_at(10.25) - 0.4).abs() < f32::EPSILON);
    assert!(!tween.is_complete(10.499));
    assert!(tween.is_complete(10.5));
    assert_eq!(playback.gain_at(10.5), 0.0);
}

#[test]
fn three_second_audio_stop_keeps_state_until_fade_endpoint() {
    let (_, mut playback) = test_effect(1, 0.9);
    playback.tween_gain(0.0, 3_000.0, 20.0, true);
    let tween = playback.tween.unwrap();

    assert!((playback.gain_at(21.5) - 0.45).abs() < f32::EPSILON);
    assert!(!tween.is_complete(22.999));
    assert!(tween.is_complete(23.0));
    assert_eq!(playback.gain_at(23.0), 0.0);
}

#[test]
fn stopping_one_effect_id_does_not_change_another() {
    let (first_id, mut first) = test_effect(1, 0.8);
    let (second_id, second) = test_effect(2, 0.6);
    first.tween_gain(0.0, 500.0, 30.0, true);
    let effects = HashMap::from([(first_id, first), (second_id, second)]);

    assert!(effects[&1].tween.unwrap().stop_when_complete);
    assert!(effects[&2].tween.is_none());
    assert_eq!(effects[&2].gain_at(30.25), 0.6);
}

#[test]
fn continuing_same_loop_effect_preserves_active_sound_key() {
    let (_, mut playback) = test_effect(1, 0.7);
    let active_key = playback.active_key.clone();

    playback.continue_same_target(0.4, 500.0, 40.0);

    assert_eq!(playback.active_key, active_key);
    assert!(playback.continued);
    assert!((playback.gain_at(40.25) - 0.55).abs() < f32::EPSILON);
}

#[test]
fn voice_duck_gain_restores_to_original_bgm_target() {
    let mut playback = test_bgm("bgm01", "sound/bgm/bgm01.ogg", 0.8);
    let restore_gain = playback.gain;
    playback.tween_gain(playback.gain * 0.5, 100.0, 50.0, false);
    assert_eq!(playback.gain_at(50.1), 0.4);

    playback.tween_gain(restore_gain, 500.0, 50.1, false);
    assert!((playback.gain_at(50.35) - 0.6).abs() < f32::EPSILON);
    assert_eq!(playback.gain_at(50.6), restore_gain);
}

#[test]
fn voice_ducks_only_matching_character_loop_voice() {
    assert_eq!(loop_voice_effective_gain("asu", Some("asu"), 0.7), 0.0);
    assert_eq!(loop_voice_effective_gain("hiy", Some("asu"), 0.7), 0.7);
    assert_eq!(loop_voice_effective_gain("asu", None, 0.7), 0.7);
}

#[test]
fn audio_gain_tween_uses_explicit_time_without_runtime_clock() {
    let tween = AudioGainTween::new(1.0, 0.0, 500.0, 60.0, true);
    assert_eq!(tween.value_at(60.25), 0.5);
    assert!(tween.is_complete(60.5));
}
