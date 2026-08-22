mod engine;
mod flowchart;

use anyhow::{Context, Result};
pub use artemis_ast_runtime::{assets, ast, config, gameselect, parser, pfs};
use assets::AssetSource;
use engine::{Engine, discover_scripts};
use flowchart::FlowGraph;
use gameselect::{GameSource, discover_games};
use macroquad::prelude::*;
use std::{
    collections::HashMap,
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
        eprintln!("[load error] runtime initialization: {error:#}");
        show_runtime_error(&error, None).await;
    }
}

async fn show_runtime_error(error: &anyhow::Error, font: Option<&Font>) {
    loop {
        clear_background(Color::new(0.04, 0.02, 0.03, 1.0));
        draw_text_ex(
            "Artemis AST Runtime error",
            50.0,
            90.0,
            TextParams {
                font,
                font_size: 38,
                color: RED,
                ..Default::default()
            },
        );
        for (index, line) in format!("{error:#}").lines().enumerate() {
            draw_text_ex(
                line,
                50.0,
                145.0 + index as f32 * 30.0,
                TextParams {
                    font,
                    font_size: 24,
                    color: WHITE,
                    ..Default::default()
                },
            );
        }
        draw_text_ex(
            "Press Escape to close",
            50.0,
            screen_height() - 50.0,
            TextParams {
                font,
                font_size: 22,
                color: GRAY,
                ..Default::default()
            },
        );
        if is_key_pressed(KeyCode::Escape) {
            break;
        }
        next_frame().await;
    }
}

async fn run() -> Result<()> {
    let arguments = env::args().skip(1).collect::<Vec<_>>();
    let explicit_source = arguments.first().filter(|argument| {
        let path = Path::new(argument);
        path.is_dir() || pfs::is_archive_path(path)
    });
    let (assets, explicit_script) = if let Some(source) = explicit_source {
        let source_path = PathBuf::from(source);
        let assets = AssetSource::open(&source_path)
            .with_context(|| format!("failed to load asset source {}", source_path.display()))?;
        (assets, arguments.get(1).cloned())
    } else {
        let games = discover_games(Path::new("."))?;
        anyhow::ensure!(
            !games.is_empty(),
            "no games found under gamepfs; expected gamepfs/<game>/root.pfs or dev/unpacked_assets_<game>"
        );
        let game = game_selector(&games).await?;
        let assets =
            AssetSource::open_with_external_root(&game.asset_path, game.external_root.clone())
                .with_context(|| {
                    format!(
                        "failed to load game {} from {}",
                        game.name,
                        game.asset_path.display()
                    )
                })?;
        (assets, arguments.first().cloned())
    };
    let start_script = assets.config().start_script_name();
    anyhow::ensure!(
        assets.contains(&assets.config().script_asset(&start_script))
            || !assets.list_scripts()?.is_empty(),
        "asset source contains no AST scripts: {}",
        assets.description()
    );

    let font_path = assets.config().font_path.clone();
    let font = match assets.read(&font_path) {
        Ok(bytes) => match load_ttf_font_from_bytes(&bytes) {
            Ok(font) => Some(font),
            Err(error) => {
                eprintln!("[load error] failed to decode font {font_path}: {error}");
                None
            }
        },
        Err(_) => None,
    };

    let window_width = assets.config().logical_width.clamp(1, i64::from(u16::MAX)) as f32;
    let window_height = assets.config().logical_height.clamp(1, i64::from(u16::MAX)) as f32;
    request_new_screen_size(window_width, window_height);
    // Macroquad updates its screen dimensions from the following resize event.
    // Waiting one frame prevents the launcher or first game frame from retaining
    // the previous game's/default 1280×720 viewport.
    next_frame().await;

    let scripts = discover_scripts(&assets).context("failed to list AST scripts")?;
    let flowchart = FlowGraph::load(&assets, &scripts).context("failed to build flowchart")?;
    let script = match explicit_script {
        Some(script) => script,
        None => launcher(&scripts, &flowchart, &start_script, font.as_ref()).await?,
    };
    let engine_result = match Engine::load(assets, &script) {
        Ok(engine) => engine.run(font.as_ref()).await,
        Err(error) => Err(error),
    };
    if let Err(error) = engine_result {
        eprintln!("[load error] engine runtime: {error:#}");
        show_runtime_error(&error, font.as_ref()).await;
    }
    Ok(())
}

async fn game_selector(games: &[GameSource]) -> Result<GameSource> {
    let mut selected = 0usize;
    let mut scroll = 0usize;
    let visible = 10usize;

    loop {
        if is_key_pressed(KeyCode::Up) {
            selected = selected.saturating_sub(1);
        }
        if is_key_pressed(KeyCode::Down) {
            selected = (selected + 1).min(games.len() - 1);
        }
        if is_key_pressed(KeyCode::PageUp) {
            selected = selected.saturating_sub(visible);
        }
        if is_key_pressed(KeyCode::PageDown) {
            selected = (selected + visible).min(games.len() - 1);
        }
        if selected < scroll {
            scroll = selected;
        }
        if selected >= scroll + visible {
            scroll = selected + 1 - visible;
        }
        if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::Space) {
            return Ok(complete_game_selection(games[selected].clone()).await);
        }
        if is_key_pressed(KeyCode::Escape) {
            anyhow::bail!("game selection closed");
        }

        clear_background(Color::new(0.025, 0.035, 0.065, 1.0));
        draw_text("Artemis AST - Game Select", 65.0, 82.0, 38.0, WHITE);
        draw_text("Select the game to launch", 67.0, 125.0, 23.0, LIGHTGRAY);
        let mouse = vec2(mouse_position().0, mouse_position().1);
        for (row, index) in (scroll..games.len().min(scroll + visible)).enumerate() {
            let y = 165.0 + row as f32 * 48.0;
            let rect = Rect::new(65.0, y, 850.0, 40.0);
            let hovered = rect.contains(mouse);
            if hovered {
                selected = index;
            }
            draw_rectangle(
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                if index == selected {
                    Color::new(0.18, 0.40, 0.68, 1.0)
                } else {
                    Color::new(0.08, 0.12, 0.20, 1.0)
                },
            );
            draw_rectangle_lines(rect.x, rect.y, rect.w, rect.h, 1.5, LIGHTGRAY);
            draw_text(&games[index].name, rect.x + 18.0, y + 28.0, 25.0, WHITE);
            if hovered && is_mouse_button_pressed(MouseButton::Left) {
                return Ok(complete_game_selection(games[index].clone()).await);
            }
        }
        draw_text(
            format!("{} / {}", selected + 1, games.len()),
            940.0,
            650.0,
            22.0,
            GRAY,
        );
        draw_text(
            "Up/Down: Select   Enter/Space/Click: Confirm   Escape: Exit",
            65.0,
            690.0,
            20.0,
            GRAY,
        );
        next_frame().await;
    }
}

async fn complete_game_selection(game: GameSource) -> GameSource {
    loop {
        next_frame().await;
        if !is_key_down(KeyCode::Enter)
            && !is_key_down(KeyCode::Space)
            && !is_mouse_button_down(MouseButton::Left)
        {
            return game;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LauncherPage {
    Scripts,
    Flowchart,
}

async fn launcher(
    scripts: &[String],
    graph: &FlowGraph,
    start_script: &str,
    font: Option<&Font>,
) -> Result<String> {
    anyhow::ensure!(!scripts.is_empty(), "no scenario scripts found");
    let mut page = LauncherPage::Scripts;
    let mut selected = scripts
        .iter()
        .position(|name| name.eq_ignore_ascii_case(start_script))
        .unwrap_or(0);
    let mut flow_selected = graph
        .nodes
        .iter()
        .position(|node| node.script.eq_ignore_ascii_case(start_script))
        .unwrap_or(0);
    let mut scroll = selected.saturating_sub(5);
    let mut flow_offset = vec2(40.0, 30.0);
    let visible = 13usize;

    loop {
        let scripts_tab = Rect::new(65.0, 105.0, 190.0, 42.0);
        let flowchart_tab = Rect::new(265.0, 105.0, 190.0, 42.0);
        let mouse = vec2(mouse_position().0, mouse_position().1);
        if is_key_pressed(KeyCode::Tab) || is_key_pressed(KeyCode::F) {
            page = match page {
                LauncherPage::Scripts => LauncherPage::Flowchart,
                LauncherPage::Flowchart => LauncherPage::Scripts,
            };
        }
        if is_mouse_button_pressed(MouseButton::Left) {
            if scripts_tab.contains(mouse) {
                page = LauncherPage::Scripts;
            } else if flowchart_tab.contains(mouse) {
                page = LauncherPage::Flowchart;
            }
        }
        if is_key_pressed(KeyCode::Escape) {
            if page == LauncherPage::Flowchart {
                page = LauncherPage::Scripts;
            } else {
                anyhow::bail!("launcher closed");
            }
        }

        clear_background(Color::new(0.025, 0.035, 0.065, 1.0));
        draw_launcher_header(font, page, scripts_tab, flowchart_tab);
        let chosen = match page {
            LauncherPage::Scripts => {
                draw_script_launcher(scripts, font, &mut selected, &mut scroll, visible)
            }
            LauncherPage::Flowchart => {
                draw_flowchart_launcher(graph, font, &mut flow_selected, &mut flow_offset, mouse)
            }
        };
        if let Some(script) = chosen {
            return Ok(script);
        }
        next_frame().await;
    }
}

fn draw_launcher_header(
    font: Option<&Font>,
    page: LauncherPage,
    scripts_tab: Rect,
    flowchart_tab: Rect,
) {
    draw_text_ex(
        "Artemis AST — Native Rust Runtime",
        65.0,
        72.0,
        TextParams {
            font,
            font_size: 36,
            color: WHITE,
            ..Default::default()
        },
    );
    for (rect, label, active) in [
        (scripts_tab, "シナリオ一覧", page == LauncherPage::Scripts),
        (
            flowchart_tab,
            "フローチャート",
            page == LauncherPage::Flowchart,
        ),
    ] {
        draw_rectangle(
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            if active {
                Color::new(0.18, 0.40, 0.68, 1.0)
            } else {
                Color::new(0.08, 0.12, 0.20, 1.0)
            },
        );
        draw_rectangle_lines(rect.x, rect.y, rect.w, rect.h, 1.5, LIGHTGRAY);
        draw_text_ex(
            label,
            rect.x + 18.0,
            rect.y + 29.0,
            TextParams {
                font,
                font_size: 22,
                color: WHITE,
                ..Default::default()
            },
        );
    }
    draw_text_ex(
        "Tab / F: 画面切替",
        1020.0,
        134.0,
        TextParams {
            font,
            font_size: 17,
            color: GRAY,
            ..Default::default()
        },
    );
}

fn draw_script_launcher(
    scripts: &[String],
    font: Option<&Font>,
    selected: &mut usize,
    scroll: &mut usize,
    visible: usize,
) -> Option<String> {
    if is_key_pressed(KeyCode::Up) {
        *selected = selected.saturating_sub(1);
    }
    if is_key_pressed(KeyCode::Down) {
        *selected = (*selected + 1).min(scripts.len() - 1);
    }
    if is_key_pressed(KeyCode::PageUp) {
        *selected = selected.saturating_sub(visible);
    }
    if is_key_pressed(KeyCode::PageDown) {
        *selected = (*selected + visible).min(scripts.len() - 1);
    }
    if *selected < *scroll {
        *scroll = *selected;
    }
    if *selected >= *scroll + visible {
        *scroll = *selected + 1 - visible;
    }
    if is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::Space) {
        return Some(scripts[*selected].clone());
    }
    let mouse = vec2(mouse_position().0, mouse_position().1);
    for (row, index) in (*scroll..scripts.len().min(*scroll + visible)).enumerate() {
        let y = 169.0 + row as f32 * 39.0;
        let rect = Rect::new(65.0, y, 840.0, 34.0);
        let hovered = rect.contains(mouse);
        if hovered {
            *selected = index;
        }
        if index == *selected {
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
                color: if index == *selected { WHITE } else { LIGHTGRAY },
                ..Default::default()
            },
        );
        if hovered && is_mouse_button_pressed(MouseButton::Left) {
            return Some(scripts[index].clone());
        }
    }
    draw_text_ex(
        format!("{} / {}", *selected + 1, scripts.len()),
        930.0,
        690.0,
        TextParams {
            font,
            font_size: 20,
            color: GRAY,
            ..Default::default()
        },
    );
    None
}

fn draw_flowchart_launcher(
    graph: &FlowGraph,
    font: Option<&Font>,
    selected: &mut usize,
    offset: &mut Vec2,
    mouse: Vec2,
) -> Option<String> {
    const NODE_W: f32 = 270.0;
    const NODE_H: f32 = 60.0;
    const COLUMN_W: f32 = 380.0;
    const ROW_H: f32 = 86.0;
    let canvas = Rect::new(20.0, 158.0, 1240.0, 542.0);
    let mut row_counts = HashMap::new();
    for node in &graph.nodes {
        *row_counts.entry(node.depth).or_insert(0usize) += 1;
    }
    let max_depth = graph.nodes.iter().map(|node| node.depth).max().unwrap_or(0);
    let max_rows = row_counts.values().copied().max().unwrap_or(1);
    let content_width = max_depth as f32 * COLUMN_W + NODE_W;
    let content_height = max_rows as f32 * ROW_H - (ROW_H - NODE_H);
    let speed = if is_key_down(KeyCode::LeftShift) {
        18.0
    } else {
        8.0
    };
    offset.x += speed
        * (i32::from(is_key_down(KeyCode::Right)) - i32::from(is_key_down(KeyCode::Left))) as f32;
    offset.y += speed
        * (i32::from(is_key_down(KeyCode::Down)) - i32::from(is_key_down(KeyCode::Up))) as f32;
    let wheel = mouse_wheel().1.clamp(-3.0, 3.0);
    offset.y += wheel * 28.0;
    offset.x = offset
        .x
        .clamp((canvas.w - content_width - 40.0).min(40.0), 40.0);
    offset.y = offset
        .y
        .clamp((canvas.h - content_height - 40.0).min(30.0), 30.0);

    let mut rows = HashMap::new();
    let positions = graph
        .nodes
        .iter()
        .map(|node| {
            let row = rows.entry(node.depth).or_insert(0usize);
            let position = vec2(
                canvas.x + offset.x + node.depth as f32 * COLUMN_W,
                canvas.y + offset.y + *row as f32 * ROW_H,
            );
            *row += 1;
            position
        })
        .collect::<Vec<_>>();

    draw_rectangle(
        canvas.x,
        canvas.y,
        canvas.w,
        canvas.h,
        Color::new(0.018, 0.025, 0.045, 1.0),
    );
    for (edge_index, edge) in graph.edges.iter().enumerate() {
        let from = positions[edge.from] + vec2(NODE_W, NODE_H * 0.5);
        let to = positions[edge.to] + vec2(0.0, NODE_H * 0.5);
        if !canvas.contains(from) && !canvas.contains(to) {
            continue;
        }
        let related = edge.from == *selected || edge.to == *selected;
        let route_x = if to.x > from.x + 24.0 {
            from.x + 28.0 + (edge_index % 7) as f32 * 7.0
        } else {
            from.x + 45.0 + (edge_index % 7) as f32 * 7.0
        };
        let base = if edge.fallback {
            Color::new(0.65, 0.68, 0.75, 1.0)
        } else if edge.conditional {
            Color::new(0.98, 0.66, 0.20, 1.0)
        } else {
            Color::new(0.42, 0.68, 0.95, 1.0)
        };
        let color = if related {
            base
        } else {
            Color::new(base.r, base.g, base.b, 0.10)
        };
        let thickness = if related { 3.5 } else { 1.0 };
        draw_line(from.x, from.y, route_x, from.y, thickness, color);
        draw_line(route_x, from.y, route_x, to.y, thickness, color);
        draw_line(route_x, to.y, to.x, to.y, thickness, color);
        draw_triangle(
            vec2(to.x, to.y),
            vec2(to.x - 9.0, to.y - 5.0),
            vec2(to.x - 9.0, to.y + 5.0),
            color,
        );
        if related && let Some(label) = &edge.label {
            let label = abbreviated(label, 52);
            let label_x = (from.x + 5.0).min(canvas.right() - 430.0);
            let label_y = from.y - 8.0 - (edge_index % 3) as f32 * 15.0;
            draw_rectangle(
                label_x - 3.0,
                label_y - 14.0,
                measure_text(&label, font, 14, 1.0).width + 6.0,
                18.0,
                Color::new(0.02, 0.03, 0.055, 0.92),
            );
            draw_text_ex(
                &label,
                label_x,
                label_y,
                TextParams {
                    font,
                    font_size: 14,
                    color: base,
                    ..Default::default()
                },
            );
        }
    }

    let mut chosen = None;
    for (index, (node, position)) in graph.nodes.iter().zip(&positions).enumerate() {
        let rect = Rect::new(position.x, position.y, NODE_W, NODE_H);
        if !rect.overlaps(&canvas) {
            continue;
        }
        let hovered = canvas.contains(mouse) && rect.contains(mouse);
        if hovered {
            *selected = index;
        }
        let active = index == *selected;
        draw_rectangle(
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            if active {
                Color::new(0.16, 0.38, 0.64, 0.98)
            } else {
                Color::new(0.075, 0.12, 0.20, 0.98)
            },
        );
        draw_rectangle_lines(
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            if active { 3.0 } else { 1.5 },
            WHITE,
        );
        draw_text_ex(
            &node.title,
            rect.x + 10.0,
            rect.y + 25.0,
            TextParams {
                font,
                font_size: 18,
                color: WHITE,
                ..Default::default()
            },
        );
        draw_text_ex(
            &node.script,
            rect.x + 10.0,
            rect.y + 48.0,
            TextParams {
                font,
                font_size: 14,
                color: LIGHTGRAY,
                ..Default::default()
            },
        );
        if hovered && is_mouse_button_pressed(MouseButton::Left) {
            chosen = Some(node.script.clone());
        }
    }
    if (is_key_pressed(KeyCode::Enter) || is_key_pressed(KeyCode::Space)) && !graph.nodes.is_empty()
    {
        chosen = Some(graph.nodes[*selected].script.clone());
    }
    draw_rectangle_lines(
        canvas.x,
        canvas.y,
        canvas.w,
        canvas.h,
        2.0,
        Color::new(0.3, 0.4, 0.6, 1.0),
    );
    draw_text_ex(
        "矢印: 移動 / Wheel: 縦移動 / 選択ノードの経路を強調 / 橙: 選択・条件 / 灰: その他",
        32.0,
        687.0,
        TextParams {
            font,
            font_size: 17,
            color: LIGHTGRAY,
            ..Default::default()
        },
    );
    chosen
}

fn abbreviated(text: &str, max_characters: usize) -> String {
    let mut characters = text.chars();
    let prefix = characters.by_ref().take(max_characters).collect::<String>();
    if characters.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}
