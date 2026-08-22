use crate::assets::AssetSource;
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command as ProcessCommand, Stdio},
    sync::mpsc::{Receiver, sync_channel},
    thread,
};

pub(super) struct MovieDecoder {
    pub(super) process: Child,
    pub(super) frames: Receiver<Vec<u8>>,
}

#[cfg(test)]
pub(super) fn resolve_movie_path(assets: &AssetSource, logical_name: &str) -> Option<PathBuf> {
    resolve_movie_path_with_extension(assets, logical_name, None)
}

pub(super) fn resolve_movie_path_with_extension(
    assets: &AssetSource,
    logical_name: &str,
    preferred_extension: Option<&str>,
) -> Option<PathBuf> {
    let config = assets.config();
    let mut names = vec![logical_name];
    if logical_name == "op" {
        // Hamidashi's externally converted opening uses this obfuscated physical
        // filename. Keep it as a compatibility fallback after the logical name.
        names.push("omt2rs7");
    }
    let native_extension = config.movie_extension.trim_start_matches('.');
    let preferred_extension = preferred_extension
        .unwrap_or_default()
        .trim_start_matches('.');
    let mut extensions = vec![preferred_extension, native_extension, "mp4", "ogv"];
    extensions.retain(|extension| !extension.is_empty());
    extensions.dedup();
    let conversion_path = crate::config::join(&config.movie_path, "mb");

    for name in names {
        let normalized = name.replace('\\', "/");
        let stem = normalized
            .strip_suffix(&config.movie_extension)
            .unwrap_or(&normalized);
        for directory in [&config.movie_path, &conversion_path] {
            for extension in &extensions {
                let filename = if extension.is_empty() {
                    stem.to_owned()
                } else {
                    format!("{stem}.{extension}")
                };
                let path = assets.external_path(&crate::config::join(directory, &filename));
                if path.is_file() {
                    return Some(path);
                }
            }
        }
    }
    None
}

fn multimedia_tool_candidates(name: &str) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(executable) = std::env::current_exe()
        && let Some(directory) = executable.parent()
    {
        candidates.push(directory.join(format!("{name}.exe")));
    }
    candidates.push(PathBuf::from(name));
    candidates
}

fn configure_hidden_process(command: &mut ProcessCommand) {
    #[cfg(windows)]
    command.creation_flags(0x0800_0000);
}

pub(super) fn spawn_movie_decoder(path: &Path, width: u32, height: u32) -> Option<MovieDecoder> {
    let frame_bytes = width as usize * height as usize * 4;
    let video_filter = format!(
        "scale={width}:{height}:force_original_aspect_ratio=decrease,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2:black"
    );
    for executable in multimedia_tool_candidates("ffmpeg") {
        let mut command = ProcessCommand::new(executable);
        command
            .args(["-loglevel", "error", "-re", "-i"])
            .arg(path)
            .args(["-an", "-vf"])
            .arg(&video_filter)
            .args(["-pix_fmt", "rgba", "-f", "rawvideo", "pipe:1"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        configure_hidden_process(&mut command);
        let Ok(mut process) = command.spawn() else {
            continue;
        };
        let Some(mut output) = process.stdout.take() else {
            let _ = process.kill();
            continue;
        };
        let (sender, frames) = sync_channel(2);
        thread::spawn(move || {
            loop {
                let mut frame = vec![0; frame_bytes];
                if output.read_exact(&mut frame).is_err() || sender.send(frame).is_err() {
                    break;
                }
            }
        });
        return Some(MovieDecoder { process, frames });
    }
    None
}

pub(super) fn spawn_movie_audio(path: &Path) -> Option<Child> {
    for executable in multimedia_tool_candidates("ffplay") {
        let mut command = ProcessCommand::new(executable);
        command
            .args(["-loglevel", "error", "-nodisp", "-autoexit"])
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        configure_hidden_process(&mut command);
        if let Ok(child) = command.spawn() {
            return Some(child);
        }
    }
    None
}

pub(super) fn movie_finished(player: &mut Child) -> bool {
    player.try_wait().ok().flatten().is_some()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct StaffRollSpec {
    pub(super) background: &'static str,
    pub(super) text: &'static str,
    pub(super) fallback_bgm: &'static str,
    pub(super) bgm_index: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct StaffImagePart {
    pub(super) key: String,
    pub(super) x: f32,
    pub(super) y: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct StaffImageComposite {
    pub(super) height: f32,
    pub(super) parts: Vec<StaffImagePart>,
}

pub(super) fn staff_roll_spec(character: &str) -> Option<StaffRollSpec> {
    let (background, text, fallback_bgm, bgm_index) = match character {
        "妃愛" => ("hiy_bg", "hiy_tx", "bgm_hiy", None),
        "華乃" => ("kan_bg", "kan_tx", "bgm_kan", None),
        "あすみ" => ("asu_bg", "asu_tx", "bgm_asu", None),
        "詩桜" => ("shi_bg", "shi_tx", "bgm_shi", None),
        "瑠莉" => ("z01_bg", "z01_tx", "bgm_ed1", Some(0)),
        "美琴" => ("z02_bg", "z02_tx", "bgm_ed2", Some(1)),
        "悠" => ("z03_bg", "z03_tx", "bgm_ed3", Some(2)),
        "みなと" => ("z04_bg", "z04_tx", "bgm_ed4", Some(3)),
        _ => return None,
    };
    Some(StaffRollSpec {
        background,
        text,
        fallback_bgm,
        bgm_index,
    })
}

pub(super) fn staff_roll_bgm(config: &crate::config::GameConfig, spec: StaffRollSpec) -> &str {
    spec.bgm_index
        .and_then(|index| config.staff_bgm(index))
        .unwrap_or(spec.fallback_bgm)
}

pub(super) fn staff_image_base(config: &crate::config::GameConfig, language: &str) -> String {
    let root = config.image_directory("staff");
    config
        .staff_directory(language)
        .map_or(root.clone(), |directory| {
            crate::config::join(&root, &directory)
        })
}

pub(super) fn parse_staff_image_composite(
    source: &str,
    base: &str,
    image_extension: &str,
) -> Option<StaffImageComposite> {
    let table = crate::parser::parse_document(source).ok()?;
    if table.string("mode") != Some("cut") {
        return None;
    }
    let height = table.table("base")?.number("h")? as f32;
    let parts = table
        .array
        .iter()
        .filter_map(|value| match value {
            crate::parser::Value::Table(part) => {
                let file = part.string("file")?;
                let file = if file.ends_with(image_extension) {
                    file.to_owned()
                } else {
                    format!("{file}{image_extension}")
                };
                Some(StaffImagePart {
                    key: crate::config::join(base, &file),
                    x: part.number("x").unwrap_or(0.0) as f32,
                    y: part.number("y").unwrap_or(0.0) as f32,
                })
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    if height <= 0.0 || parts.is_empty() {
        return None;
    }
    Some(StaffImageComposite { height, parts })
}

pub(super) fn staff_image_composite(
    assets: &AssetSource,
    base: &str,
    name: &str,
) -> Option<StaffImageComposite> {
    let descriptor = crate::config::join(base, &format!("{name}.ipt"));
    let source = assets.read_shift_jis_string(&descriptor).ok()?;
    let composite = parse_staff_image_composite(&source, base, &assets.config().image_extension)?;
    composite
        .parts
        .iter()
        .all(|part| assets.contains(&part.key))
        .then_some(composite)
}

pub(super) fn staff_roll_duration(assets: &AssetSource, bgm: &str) -> Option<f64> {
    let descriptor = format!("{}.sli", assets.config().sound_asset("bgm", bgm));
    let source = assets.read_string(&descriptor).ok()?;
    let positions = source
        .lines()
        .filter_map(|line| line.split_once("Position=").map(|(_, tail)| tail))
        .filter_map(|tail| tail.split(';').next())
        .filter_map(|number| number.trim().parse::<u64>().ok())
        .collect::<Vec<_>>();
    if positions.len() < 2 {
        return None;
    }
    let start = positions[0];
    let end = positions[positions.len() - 2];
    Some(end.saturating_sub(start) as f64 / 44_100.0)
}

#[cfg(test)]
mod tests {
    use super::{parse_staff_image_composite, staff_image_base, staff_roll_bgm, staff_roll_spec};
    use crate::config::GameConfig;

    #[test]
    fn maps_all_staff_roll_routes_for_both_games() {
        for character in [
            "妃愛",
            "華乃",
            "あすみ",
            "詩桜",
            "瑠莉",
            "美琴",
            "悠",
            "みなと",
        ] {
            assert!(staff_roll_spec(character).is_some());
        }
        assert!(staff_roll_spec("unknown").is_none());
    }

    #[test]
    fn raspberry_staff_bgm_uses_table_array_with_native_fallback() {
        let spec = staff_roll_spec("悠").unwrap();
        let configured = GameConfig::from_table_source(
            r#"init={staff_bgm={"custom1","custom2","custom3","custom4"}}"#,
            "staff BGM test",
        )
        .unwrap();
        assert_eq!(staff_roll_bgm(&configured, spec), "custom3");
        assert_eq!(staff_roll_bgm(&GameConfig::default(), spec), "bgm_ed3");

        let hamidashi = staff_roll_spec("妃愛").unwrap();
        assert_eq!(staff_roll_bgm(&configured, hamidashi), "bgm_hiy");
    }

    #[test]
    fn staff_base_uses_configured_language_directory_only_when_present() {
        let raspberry = GameConfig::default();
        assert_eq!(staff_image_base(&raspberry, "ja"), "image/staff");

        let hamidashi = GameConfig::from_table_source(
            r#"init={mpath={image={staff="staff"}},staff={ja="ja/"}}"#,
            "staff path test",
        )
        .unwrap();
        assert_eq!(staff_image_base(&hamidashi, "ja"), "image/staff/ja");
    }

    #[test]
    fn parses_staff_height_part_files_and_offsets_from_ipt() {
        let source = r#"ipt={
            mode="cut",
            base={"z01_tx",x=0,y=0,w=1280,h=13020,ax=640,ay=6510},
            {id=1,file="z01_tx_01",x=0,y=0},
            {id=2,file="z01_tx_02",x=12,y=4096},
            {id=3,file="z01_tx_03.png",x=-4,y=8192}
        }"#;
        let composite = parse_staff_image_composite(source, "image/hd/staff", ".png").unwrap();

        assert_eq!(composite.height, 13020.0);
        assert_eq!(composite.parts.len(), 3);
        assert_eq!(composite.parts[0].key, "image/hd/staff/z01_tx_01.png");
        assert_eq!((composite.parts[1].x, composite.parts[1].y), (12.0, 4096.0));
        assert_eq!(composite.parts[2].key, "image/hd/staff/z01_tx_03.png");
        assert_eq!((composite.parts[2].x, composite.parts[2].y), (-4.0, 8192.0));
    }
}
