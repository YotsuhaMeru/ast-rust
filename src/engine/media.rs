use super::graphics::image_base_path;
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

pub(super) fn resolve_layer_video_path(
    assets: &AssetSource,
    logical_name: &str,
    tag_path: &str,
) -> Option<PathBuf> {
    let config = assets.config();
    let normalized = logical_name.replace('\\', "/");
    let stem = [".mja", ".ogv"]
        .into_iter()
        .find_map(|extension| normalized.strip_suffix(extension))
        .unwrap_or(&normalized);
    let base = image_base_path(config, tag_path);
    ["mja", "ogv"]
        .into_iter()
        .map(|extension| crate::config::join(&base, &format!("{stem}.{extension}")))
        .find_map(|candidate| assets.loose_file_path(&candidate))
}

pub(super) fn layer_video_alpha_path(path: &Path) -> Option<PathBuf> {
    let stem = path.file_stem()?.to_str()?;
    let extension = path.extension()?.to_str()?;
    let alpha = path.with_file_name(format!("{stem}_m.{extension}"));
    alpha.is_file().then_some(alpha)
}

pub(super) fn resolve_movie_path_with_extension(
    assets: &AssetSource,
    logical_name: &str,
    preferred_extension: Option<&str>,
) -> Option<PathBuf> {
    let config = assets.config();
    let physical_name = config.movie_file(logical_name);
    let mut names = vec![physical_name];
    if physical_name != logical_name {
        names.push(logical_name);
    }
    if logical_name == "op" {
        // Older Hamidashi tables do not expose this alias. Keep the externally
        // converted physical filename as a compatibility fallback after native
        // table metadata and the logical name.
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
    spawn_scaled_movie_decoder(path, None, width, height, false)
}

pub(super) fn spawn_layer_video_decoder(
    path: &Path,
    alpha_path: Option<&Path>,
    width: u32,
    height: u32,
    looped: bool,
) -> Option<MovieDecoder> {
    spawn_scaled_movie_decoder(path, alpha_path, width, height, looped)
}

fn spawn_scaled_movie_decoder(
    path: &Path,
    alpha_path: Option<&Path>,
    width: u32,
    height: u32,
    looped: bool,
) -> Option<MovieDecoder> {
    let frame_bytes = width as usize * height as usize * 4;
    let scale = format!(
        "scale={width}:{height}:force_original_aspect_ratio=decrease,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2:color=black"
    );
    for executable in multimedia_tool_candidates("ffmpeg") {
        let mut command = ProcessCommand::new(executable);
        command.args(["-loglevel", "error", "-re"]);
        if looped {
            command.args(["-stream_loop", "-1"]);
        }
        command.arg("-i").arg(path);
        if let Some(alpha_path) = alpha_path {
            if looped {
                command.args(["-stream_loop", "-1"]);
            }
            command
                .arg("-i")
                .arg(alpha_path)
                .args(["-an", "-filter_complex"]);
            command.arg(format!(
                "[0:v]{scale},format=rgba[color];[1:v]{scale},format=gray[alpha];[color][alpha]alphamerge"
            ));
        } else {
            command.args(["-an", "-vf"]).arg(&scale);
        }
        command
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
    use super::{parse_staff_image_composite, staff_image_base};
    use crate::config::GameConfig;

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
