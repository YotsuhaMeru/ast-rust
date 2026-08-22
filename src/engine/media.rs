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

use super::{STAGE_H, STAGE_W};

pub(super) const MOVIE_FRAME_BYTES: usize = STAGE_W as usize * STAGE_H as usize * 4;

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

pub(super) fn spawn_movie_decoder(path: &Path) -> Option<MovieDecoder> {
    for executable in multimedia_tool_candidates("ffmpeg") {
        let mut command = ProcessCommand::new(executable);
        command
            .args(["-loglevel", "error", "-re", "-i"])
            .arg(path)
            .args([
                "-an",
                "-vf",
                "scale=1280:720:force_original_aspect_ratio=decrease,pad=1280:720:(ow-iw)/2:(oh-ih)/2:black",
                "-pix_fmt",
                "rgba",
                "-f",
                "rawvideo",
                "pipe:1",
            ])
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
                let mut frame = vec![0; MOVIE_FRAME_BYTES];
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

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct StaffRollSpec {
    pub(super) background: &'static str,
    pub(super) text: &'static str,
    pub(super) bgm: &'static str,
    pub(super) background_height: f32,
    pub(super) text_height: f32,
}

pub(super) fn staff_roll_spec(character: &str) -> Option<StaffRollSpec> {
    let (prefix, bgm, background_height, text_height) = match character {
        "妃愛" => ("hiy", "bgm_hiy", 6774.0, 12548.0),
        "華乃" => ("kan", "bgm_kan", 6774.0, 12548.0),
        "あすみ" => ("asu", "bgm_asu", 6774.0, 12548.0),
        "詩桜" => ("shi", "bgm_shi", 6774.0, 12548.0),
        _ => return None,
    };
    Some(StaffRollSpec {
        background: match prefix {
            "hiy" => "hiy_bg",
            "kan" => "kan_bg",
            "asu" => "asu_bg",
            _ => "shi_bg",
        },
        text: match prefix {
            "hiy" => "hiy_tx",
            "kan" => "kan_tx",
            "asu" => "asu_tx",
            _ => "shi_tx",
        },
        bgm,
        background_height,
        text_height,
    })
}

pub(super) fn staff_image_parts(
    assets: &AssetSource,
    base: &str,
    name: &str,
    count: usize,
) -> Vec<String> {
    (1..=count)
        .map(|index| format!("{base}/{name}_{index:02}.png"))
        .filter(|key| assets.contains(key))
        .collect()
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
    use super::staff_roll_spec;

    #[test]
    fn maps_all_staff_roll_routes() {
        for character in ["妃愛", "華乃", "あすみ", "詩桜"] {
            assert!(staff_roll_spec(character).is_some());
        }
        assert!(staff_roll_spec("unknown").is_none());
    }
}
