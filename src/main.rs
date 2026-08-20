mod assets;
mod ast;
mod engine;
mod parser;

use anyhow::{Context, Result};
use artemis_ast_runtime::pfs;
use assets::AssetSource;
use engine::{Engine, discover_scripts};
use macroquad::prelude::*;
use std::{
    env,
    path::{Path, PathBuf},
};

fn window_conf() -> Conf {
    Conf {
        window_title: "Artemis AST Rust Runtime".to_owned(),
        window_width: 1280,
        window_height: 720,
        high_dpi: true,
        window_resizable: true,
        ..Default::default()
    }
}

#[macroquad::main(window_conf)]
async fn main() {
    if let Err(error) = run().await {
        loop {
            clear_background(Color::new(0.04, 0.02, 0.03, 1.0));
            draw_text("Artemis AST Runtime error", 50.0, 90.0, 38.0, RED);
            for (index, line) in format!("{error:#}").lines().enumerate() {
                draw_text(line, 50.0, 145.0 + index as f32 * 30.0, 24.0, WHITE);
            }
            draw_text(
                "Press Escape to close",
                50.0,
                screen_height() - 50.0,
                22.0,
                GRAY,
            );
            if is_key_pressed(KeyCode::Escape) {
                break;
            }
            next_frame().await;
        }
    }
}

async fn run() -> Result<()> {
    let arguments = env::args().skip(1).collect::<Vec<_>>();
    let explicit_source = arguments.first().filter(|argument| {
        let path = Path::new(argument);
        path.is_dir() || pfs::is_archive_path(path)
    });
    let source_path = explicit_source.map_or_else(default_asset_source, PathBuf::from);
    let assets = AssetSource::open(&source_path)
        .with_context(|| format!("failed to load asset source {}", source_path.display()))?;
    anyhow::ensure!(
        assets.contains("script/gamestart.ast") || !assets.list_scripts()?.is_empty(),
        "asset source contains no AST scripts: {}",
        assets.description()
    );

    let font = assets
        .read("font/sourcehansans-medium.otf")
        .ok()
        .and_then(|bytes| load_ttf_font_from_bytes(&bytes).ok());

    let explicit_script = if explicit_source.is_some() {
        arguments.get(1).cloned()
    } else {
        arguments.first().cloned()
    };
    let script = match explicit_script {
        Some(script) => script,
        None => launcher(&assets, font.as_ref()).await?,
    };
    Engine::load(assets, &script)?.run(font.as_ref()).await
}

fn default_asset_source() -> PathBuf {
    let archive = PathBuf::from("root.pfs");
    if archive.is_file() {
        archive
    } else {
        PathBuf::from("original_unpackedgame_files")
    }
}

async fn launcher(assets: &AssetSource, font: Option<&Font>) -> Result<String> {
    let scripts = discover_scripts(assets).context("failed to list AST scripts")?;
    anyhow::ensure!(!scripts.is_empty(), "no .ast scripts found");
    let mut selected = scripts
        .iter()
        .position(|name| name == "gamestart.ast")
        .unwrap_or(0);
    let mut scroll = selected.saturating_sub(5);
    let visible = 13usize;

    loop {
        if is_key_pressed(KeyCode::Up) {
            selected = selected.saturating_sub(1);
        }
        if is_key_pressed(KeyCode::Down) {
            selected = (selected + 1).min(scripts.len() - 1);
        }
        if is_key_pressed(KeyCode::PageUp) {
            selected = selected.saturating_sub(visible);
        }
        if is_key_pressed(KeyCode::PageDown) {
            selected = (selected + visible).min(scripts.len() - 1);
        }
        if selected < scroll {
            scroll = selected;
        }
        if selected >= scroll + visible {
            scroll = selected + 1 - visible;
        }
        if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::Space) {
            return Ok(scripts[selected].clone());
        }
        if is_key_pressed(KeyCode::Escape) {
            anyhow::bail!("launcher closed");
        }

        clear_background(Color::new(0.025, 0.035, 0.065, 1.0));
        draw_text_ex(
            "Artemis AST — Native Rust Runtime",
            70.0,
            75.0,
            TextParams {
                font,
                font_size: 37,
                color: WHITE,
                ..Default::default()
            },
        );
        draw_text_ex(
            "シナリオを選択してください（↑↓ / Enter / マウス）",
            72.0,
            116.0,
            TextParams {
                font,
                font_size: 23,
                color: LIGHTGRAY,
                ..Default::default()
            },
        );
        draw_text_ex(
            "コンパイル済み ASB およびシステム Lua は使用しません",
            72.0,
            148.0,
            TextParams {
                font,
                font_size: 19,
                color: GRAY,
                ..Default::default()
            },
        );

        for (row, index) in (scroll..scripts.len().min(scroll + visible)).enumerate() {
            let y = 178.0 + row as f32 * 38.0;
            let rect = Rect::new(65.0, y, 840.0, 33.0);
            let mouse = mouse_position();
            let hovered = rect.contains(vec2(mouse.0, mouse.1));
            if hovered {
                selected = index;
            }
            if index == selected {
                draw_rectangle(
                    rect.x,
                    rect.y,
                    rect.w,
                    rect.h,
                    Color::new(0.18, 0.32, 0.55, 0.9),
                );
            }
            draw_text_ex(
                &scripts[index],
                82.0,
                y + 25.0,
                TextParams {
                    font,
                    font_size: 22,
                    color: if index == selected { WHITE } else { LIGHTGRAY },
                    ..Default::default()
                },
            );
            if hovered && is_mouse_button_pressed(MouseButton::Left) {
                return Ok(scripts[index].clone());
            }
        }
        draw_text_ex(
            format!("{} / {}", selected + 1, scripts.len()),
            930.0,
            690.0,
            TextParams {
                font,
                font_size: 20,
                color: GRAY,
                ..Default::default()
            },
        );
        next_frame().await;
    }
}
