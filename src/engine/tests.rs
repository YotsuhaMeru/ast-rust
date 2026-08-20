use super::{
    FramedForeground, ImageLayer, Layer, LayerAnimation,
    graphics::{
        image_animation_descriptor, image_base_path, image_candidates, parse_image_animation,
        png_position,
    },
    media::{resolve_movie_path, staff_roll_duration},
    preload::script_preload_assets,
    runtime::{foreground_animation_defaults, foreground_animation_duration},
    scene::{
        animation_frame_at, apply_background_layer_to, apply_foreground_to,
        apply_framed_foreground_to, attach_foreground_to_frame, background_layer_from_command,
        evaluate_flag_condition, evaluate_flag_expression, foreground_changes_composition,
        frame_center_x, framed_foreground_from_command, framed_foreground_offset,
        layer_animation_offset, message_portrait_file, message_portrait_path, parse_hex_color,
        unsupported_warning, warning_is_new,
    },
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
    assert_eq!(image_base_path(":sys/"), "image/sys");
    assert_eq!(image_base_path(":ani/"), "image/anime");
    assert_eq!(image_base_path(":ani/effect/"), "image/anime/effect");
    assert_eq!(image_base_path(":fgf/"), "image/sys");
    assert_eq!(image_base_path(":hev/route/"), "image/evmask/route");
    assert_eq!(image_base_path(":rule/"), "image/rule");
    assert_eq!(image_base_path(":mask/"), "image/mask");
    assert_eq!(image_base_path(":line/"), "image/line");
    assert_eq!(
        image_animation_descriptor("line2", ":ani/"),
        "image/anime/line2.ipt"
    );
}

#[test]
fn resolves_image_names_with_extensions_and_embedded_paths() {
    assert_eq!(
        image_candidates("bg001.png", ":bg/"),
        ["image/bg/bg001.png", "image/bg001.png"]
    );
    assert_eq!(
        image_candidates("image/ev/ev_com_01/event.png", ":bg/"),
        [
            "image/bg/image/ev/ev_com_01/event.png",
            "image/ev/ev_com_01/event.png"
        ]
    );
    assert_eq!(
        image_candidates("ev\\ev_com_01\\event", ":bg/"),
        [
            "image/bg/ev/ev_com_01/event.png",
            "image/ev/ev_com_01/event.png"
        ]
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
            level: 5.0,
            animation_frames: Vec::new(),
            animation_frame_seconds: 0.0,
            animation_started: 0.0,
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
        level: 0.0,
        animation_frames: Vec::new(),
        animation_frame_seconds: 0.0,
        animation_started: 0.0,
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
fn base_background_command_does_not_create_overlay_layer() {
    let command = background_command(r#"{{"bg",file="bg001",path=":bg/"}}"#);
    assert!(background_layer_from_command(&command).is_none());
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
    assert_eq!(animation.frames, ["line21", "line22", "line23"]);
    assert!((animation.frame_seconds - 0.1).abs() < f64::EPSILON);

    let mut layer = background_layer_from_command(&background_command(
        r#"{{"bg",file="line2",id=8,lv=8,path=":ani/"}}"#,
    ))
    .unwrap();
    layer.animation_frames = animation.frames;
    layer.animation_frame_seconds = animation.frame_seconds;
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
fn framed_foreground_matches_native_frame_mapping_and_lifecycle() {
    let open = framed_foreground_command(
        r#"{{"fgf",frame="frame_ctr",ch="妃愛",disp="出左",bgpx=":bg/",bg="bg005_c",mode=3}}"#,
    );
    let mut frames = Vec::<FramedForeground>::new();
    let mut foregrounds = Vec::new();
    assert!(apply_framed_foreground_to(
        &mut frames,
        &mut foregrounds,
        &open,
        10.0
    ));
    assert_eq!(frame_center_x("frame_ctr"), Some(960.0));
    assert_eq!(frames[0].background_file, "bg005_c");
    assert_eq!(framed_foreground_offset(&frames[0], 10.0), 80.0);
    assert_eq!(framed_foreground_offset(&frames[0], 10.25), 0.0);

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
        "妃愛"
    ));
    assert!(foregrounds.is_empty());
    assert_eq!(frames[0].foreground.as_ref().unwrap().x, 320.0);

    let close = framed_foreground_command(r#"{{"fgf",frame="frame_ctr",disp="消右",mode=-1}}"#);
    assert!(apply_framed_foreground_to(
        &mut frames,
        &mut foregrounds,
        &close,
        11.0
    ));
    assert!(frames.is_empty());
}

#[test]
fn framed_foreground_uses_native_defaults_and_rejects_unknown_frames() {
    let command = framed_foreground_command(
        r#"{{"fgf",frame="frame_rts",ch="詩乃",disp="出",bg="black",mode=3}}"#,
    );
    let frame = framed_foreground_from_command(&command, 3.0).unwrap();
    assert_eq!(frame_center_x("frame_rts"), Some(1100.0));
    assert_eq!(frame.background_path, ":bg/");
    assert_eq!(frame.duration, 0.25);
    assert_eq!(frame.entry_x, 0.0);
    assert!(
        framed_foreground_from_command(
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
fn foreground_animation_timings_match_native_tween_sequences() {
    assert_eq!(foreground_animation_defaults("おじぎ"), Some((600.0, 20.0)));
    assert_eq!(foreground_animation_duration("びっくり", 120.0), 240.0);
    assert_eq!(foreground_animation_duration("おじぎ", 600.0), 1_500.0);
    assert_eq!(foreground_animation_duration("うなづく", 120.0), 240.0);
    assert_eq!(foreground_animation_duration("うんうん", 100.0), 400.0);
    assert_eq!(foreground_animation_duration("いいえ", 120.0), 480.0);
    assert_eq!(foreground_animation_duration("縦揺れ", 50.0), 450.0);
    assert_eq!(foreground_animation_defaults("停止"), None);
    assert_eq!(foreground_animation_defaults("ゆらゆら"), None);
}

#[test]
fn foreground_animation_offsets_follow_native_keyframes() {
    let animation = |action: &str, duration: f64, size: f32| LayerAnimation {
        id: 13,
        action: action.to_owned(),
        started: 10.0,
        duration,
        size,
    };

    let surprise = animation("びっくり", 0.24, 15.0);
    assert_eq!(layer_animation_offset(&surprise, 10.0).y, 0.0);
    assert_eq!(layer_animation_offset(&surprise, 10.12).y, -15.0);
    assert_eq!(layer_animation_offset(&surprise, 10.24).y, 0.0);

    let bow = animation("おじぎ", 1.5, 20.0);
    assert_eq!(layer_animation_offset(&bow, 10.6).y, 20.0);
    assert_eq!(layer_animation_offset(&bow, 11.5).y, 0.0);

    let denial = animation("いいえ", 0.48, 12.0);
    assert_eq!(layer_animation_offset(&denial, 10.12).x, -12.0);
    assert_eq!(layer_animation_offset(&denial, 10.24).x, 12.0);
    assert_eq!(layer_animation_offset(&denial, 10.48).x, 0.0);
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
    ]);

    assert!(evaluate_flag_condition(&flags, "f.hiy>=1"));
    assert!(evaluate_flag_condition(
        &flags,
        "f.kan>=2&&f.select_kyotu_25==1"
    ));
    assert!(evaluate_flag_condition(&flags, "f.missing==0"));
    assert!(evaluate_flag_condition(&flags, "f.hiy==3||f.kan>=2"));
    assert!(!evaluate_flag_condition(&flags, "f.hiy==3"));
    assert!(!evaluate_flag_condition(&flags, "danger()"));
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
    let root = std::path::Path::new("unpacked_assets");
    if !root.is_dir() {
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
fn resolves_opening_movie_alias_from_loose_movie_directory() {
    let root = std::path::Path::new(".");
    let assets = AssetSource::open(root).unwrap();
    let movie = resolve_movie_path(&assets, "op").unwrap();
    assert_eq!(
        movie.strip_prefix(root).unwrap(),
        std::path::Path::new("movie/mb/omt2rs7.mp4")
    );
}

#[test]
fn reads_staff_roll_timing_from_sli_labels() {
    let root = std::path::Path::new("unpacked_assets");
    if root.is_dir() {
        let assets = AssetSource::open(root).unwrap();
        let duration = staff_roll_duration(&assets, "bgm_hiy").unwrap();
        assert!(duration > 240.0 && duration < 250.0);
    }
}
