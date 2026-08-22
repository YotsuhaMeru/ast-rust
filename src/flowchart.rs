use crate::{
    assets::AssetSource,
    ast::{RASPBERRY_MAP_ROUTES, Script},
};
use anyhow::{Context, Result};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowNode {
    pub script: String,
    pub title: String,
    pub depth: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowEdge {
    pub from: usize,
    pub to: usize,
    pub label: Option<String>,
    pub conditional: bool,
    pub fallback: bool,
}

#[derive(Debug, Clone, Default)]
pub struct FlowGraph {
    pub nodes: Vec<FlowNode>,
    pub edges: Vec<FlowEdge>,
}

impl FlowGraph {
    pub fn load(assets: &AssetSource, script_names: &[String]) -> Result<Self> {
        let mut scripts = Vec::with_capacity(script_names.len());
        for name in script_names {
            let path = assets.config().script_asset(name);
            let source = assets
                .read_string(&path)
                .with_context(|| format!("failed to scan flowchart script {path}"))?;
            let script = Script::load_source(&source, &path)?;
            scripts.push((name.clone(), script));
        }
        Ok(Self::from_scripts_with_layout(
            scripts,
            &assets.config().script_extension,
            &assets.config().start_script_name(),
        ))
    }

    #[cfg(test)]
    fn from_scripts(scripts: Vec<(String, Script)>) -> Self {
        Self::from_scripts_with_layout(scripts, ".ast", "gamestart.ast")
    }

    fn from_scripts_with_layout(
        scripts: Vec<(String, Script)>,
        script_extension: &str,
        start_script: &str,
    ) -> Self {
        let mut nodes = scripts
            .iter()
            .map(|(name, script)| FlowNode {
                script: name.clone(),
                title: save_title(script).unwrap_or_else(|| name.clone()),
                depth: usize::MAX,
            })
            .collect::<Vec<_>>();
        let indices = nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (normalize_name(&node.script, script_extension), index))
            .collect::<HashMap<_, _>>();
        let choice_meanings = collect_choice_meanings(&scripts);
        let mut edges = Vec::new();
        let mut seen = HashSet::new();

        for (from, (script_name, script)) in scripts.iter().enumerate() {
            let branch_labels = branch_labels(script_name, script);
            for (block_index, block) in script.blocks.iter().enumerate() {
                let mut choice_number = 0usize;
                let mut preceding_conditional_jump = false;
                for command in &block.commands {
                    if command.is_external_map_select() {
                        for route in RASPBERRY_MAP_ROUTES {
                            for (stage, file) in route.scripts.iter().enumerate() {
                                let Some(&to) =
                                    indices.get(&normalize_name(file, script_extension))
                                else {
                                    continue;
                                };
                                let label =
                                    Some(format!("{} マップ{}回目", route.caption, stage + 1));
                                if seen.insert((from, to, label.clone(), true, false)) {
                                    edges.push(FlowEdge {
                                        from,
                                        to,
                                        label,
                                        conditional: true,
                                        fallback: false,
                                    });
                                }
                            }
                        }
                        continue;
                    }
                    if command.is_choice_option() {
                        choice_number += 1;
                    }
                    if !matches!(
                        command.name.as_str(),
                        "jump" | "excall" | "selback" | "select"
                    ) {
                        continue;
                    }
                    let Some(file) = command.string("file") else {
                        continue;
                    };
                    let Some(&to) = indices.get(&normalize_name(file, script_extension)) else {
                        continue;
                    };
                    let condition = command.string("cond");
                    let direct_choice = (command.name == "select")
                        .then(|| choice_caption(script, block_index, choice_number))
                        .flatten();
                    let label = condition
                        .map(|condition| explain_condition(condition, &choice_meanings))
                        .or(direct_choice)
                        .or_else(|| branch_labels.get(&block_index).cloned())
                        .or_else(|| edge_label(command.name.as_str(), choice_number));
                    let conditional = condition.is_some()
                        || command.name == "select"
                        || branch_labels.contains_key(&block_index);
                    let fallback = condition.is_none()
                        && command.name == "excall"
                        && preceding_conditional_jump;
                    if seen.insert((from, to, label.clone(), conditional, fallback)) {
                        edges.push(FlowEdge {
                            from,
                            to,
                            label,
                            conditional,
                            fallback,
                        });
                    }
                    preceding_conditional_jump |= condition.is_some();
                }
            }
        }

        assign_depths(&mut nodes, &edges, script_extension, start_script);
        Self { nodes, edges }
    }
}

fn normalize_name(name: &str, extension: &str) -> String {
    let name = name.replace('\\', "/");
    let name = name.rsplit('/').next().unwrap_or(&name);
    if name
        .to_ascii_lowercase()
        .ends_with(&extension.to_ascii_lowercase())
    {
        name.to_ascii_lowercase()
    } else {
        format!(
            "{}{}",
            name.to_ascii_lowercase(),
            extension.to_ascii_lowercase()
        )
    }
}

fn save_title(script: &Script) -> Option<String> {
    script
        .blocks
        .iter()
        .flat_map(|block| &block.commands)
        .filter(|command| command.name == "savetitle")
        .find_map(|command| {
            command
                .string("title")
                .or_else(|| command.string("text"))
                .map(str::trim)
                .filter(|title| !title.is_empty())
                .map(str::to_owned)
        })
}

fn edge_label(command: &str, choice_number: usize) -> Option<String> {
    match command {
        "select" => Some(format!("選択肢 {choice_number}")),
        "selback" => Some("開始".to_owned()),
        _ => None,
    }
}

fn choice_caption(script: &Script, block_index: usize, number: usize) -> Option<String> {
    script
        .choices_for_block(block_index)
        .and_then(|choices| choices.get(number.checked_sub(1)?))
        .cloned()
}

fn branch_labels(script_name: &str, script: &Script) -> HashMap<usize, String> {
    let mut labels = HashMap::new();
    for (block_index, block) in script.blocks.iter().enumerate() {
        let mut number = 0usize;
        for command in &block.commands {
            if !command.is_choice_option() {
                continue;
            }
            number += 1;
            let Some(label) = command.string("label") else {
                continue;
            };
            let Some(position) = script.labels.get(label) else {
                continue;
            };
            let caption = choice_caption(script, block_index, number)
                .unwrap_or_else(|| format!("選択肢 {number}"));
            labels.insert(position.block, format!("{script_name}「{caption}」"));
        }
    }
    labels
}

fn collect_choice_meanings(scripts: &[(String, Script)]) -> HashMap<String, String> {
    let mut meanings = HashMap::new();
    for (script_name, script) in scripts {
        for (block_index, block) in script.blocks.iter().enumerate() {
            let mut number = 0usize;
            for command in &block.commands {
                if !command.is_choice_option() {
                    continue;
                }
                number += 1;
                let Some(expression) = command.string("exp") else {
                    continue;
                };
                let Some((flag, value)) = assignment(expression) else {
                    continue;
                };
                let caption = choice_caption(script, block_index, number)
                    .unwrap_or_else(|| format!("選択肢 {number}"));
                meanings.insert(
                    format!("{flag}=={value}"),
                    format!("{script_name}「{caption}」"),
                );
            }
        }
    }
    meanings
}

fn assignment(expression: &str) -> Option<(&str, &str)> {
    let (flag, value) = expression.split_once('=')?;
    let flag = flag.trim();
    let value = value.trim();
    (!flag.is_empty() && !value.is_empty() && !value.contains('=')).then_some((flag, value))
}

fn explain_condition(condition: &str, meanings: &HashMap<String, String>) -> String {
    let compact = condition.replace(' ', "");
    let explanations = compact
        .split("&&")
        .filter_map(|term| meanings.get(term))
        .cloned()
        .collect::<Vec<_>>();
    if explanations.is_empty() {
        format!("条件: {condition}")
    } else {
        format!("{} ({condition})", explanations.join(" + "))
    }
}

fn assign_depths(
    nodes: &mut [FlowNode],
    edges: &[FlowEdge],
    script_extension: &str,
    start_script: &str,
) {
    if nodes.is_empty() {
        return;
    }
    let roots = flow_roots(nodes, script_extension, start_script);
    let mut queue = VecDeque::new();
    for root in roots {
        nodes[root].depth = 0;
        queue.push_back(root);
    }
    while let Some(from) = queue.pop_front() {
        let next_depth = nodes[from].depth.saturating_add(1);
        for edge in edges.iter().filter(|edge| edge.from == from) {
            if nodes[edge.to].depth == usize::MAX {
                nodes[edge.to].depth = next_depth;
                queue.push_back(edge.to);
            }
        }
    }
    let unreachable_depth = nodes
        .iter()
        .filter_map(|node| (node.depth != usize::MAX).then_some(node.depth))
        .max()
        .unwrap_or(0)
        + 2;
    for node in nodes {
        if node.depth == usize::MAX {
            node.depth = unreachable_depth;
        }
    }
}

fn flow_roots(nodes: &[FlowNode], script_extension: &str, start_script: &str) -> Vec<usize> {
    let configured_start = normalize_name(start_script, script_extension);
    if let Some(root) = nodes
        .iter()
        .position(|node| normalize_name(&node.script, script_extension) == configured_start)
    {
        return vec![root];
    }

    let numbered_starts = nodes
        .iter()
        .enumerate()
        .filter_map(|(index, node)| {
            let normalized = normalize_name(&node.script, script_extension);
            let stem = normalized.strip_suffix(&script_extension.to_ascii_lowercase())?;
            let number = stem.strip_prefix("start")?;
            (!number.is_empty() && number.chars().all(|character| character.is_ascii_digit()))
                .then_some(index)
        })
        .collect::<Vec<_>>();
    if numbered_starts.is_empty() {
        vec![0]
    } else {
        numbered_starts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn script(source: &str) -> Script {
        Script::load_source(source, "test.ast").unwrap()
    }

    #[test]
    fn extracts_titles_jumps_choices_and_conditions() {
        let graph = FlowGraph::from_scripts(vec![
            (
                "gamestart.ast".to_owned(),
                script(
                    r#"ast={{{"savetitle",text="開始"},{"excall",file="route",cond="f.route==1"},{"select",file="other",text="select"}}}"#,
                ),
            ),
            ("route.ast".to_owned(), script(r#"ast={{{"return"}}}"#)),
            ("other.ast".to_owned(), script(r#"ast={{{"return"}}}"#)),
        ]);

        assert_eq!(graph.nodes[0].title, "開始");
        assert_eq!(graph.nodes[1].title, "route.ast");
        assert_eq!(graph.nodes[1].depth, 1);
        assert!(graph.edges.iter().any(|edge| {
            edge.from == 0
                && edge.to == 1
                && edge.label.as_deref() == Some("条件: f.route==1")
                && edge.conditional
        }));
        assert!(graph.edges.iter().any(|edge| {
            edge.from == 0
                && edge.to == 2
                && edge.label.as_deref() == Some("選択肢 1")
                && edge.conditional
        }));
    }

    #[test]
    fn connects_raspberry_external_map_to_all_native_route_stages() {
        let mut scripts = vec![(
            "オープニング続き.ast".to_owned(),
            script(r#"ast={{{"select",mode="ex",func="map"}}}"#),
        )];
        for route in RASPBERRY_MAP_ROUTES {
            for file in route.scripts {
                scripts.push((format!("{file}.ast"), script(r#"ast={{{"return"}}}"#)));
            }
        }

        let graph = FlowGraph::from_scripts(scripts);

        assert_eq!(graph.edges.len(), 12);
        assert!(graph.edges.iter().any(|edge| {
            graph.nodes[edge.from].script == "オープニング続き.ast"
                && graph.nodes[edge.to].script == "瑠莉-01.ast"
                && edge.label.as_deref() == Some("瑠莉 マップ1回目")
                && edge.conditional
        }));
        assert!(graph.edges.iter().any(|edge| {
            graph.nodes[edge.to].script == "みなと-04.ast"
                && edge.label.as_deref() == Some("みなと マップ3回目")
        }));
    }

    #[test]
    fn does_not_treat_hamidashi_choices_as_external_maps() {
        let graph = FlowGraph::from_scripts(vec![
            (
                "gamestart.ast".to_owned(),
                script(r#"ast={{{"select",file="route",text="select"}}}"#),
            ),
            ("route.ast".to_owned(), script(r#"ast={{{"return"}}}"#)),
        ]);

        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.edges[0].label.as_deref(), Some("選択肢 1"));
    }

    #[test]
    fn uses_title_argument_and_normalizes_extensions() {
        let graph = FlowGraph::from_scripts(vec![
            (
                "A.ast".to_owned(),
                script(r#"ast={{{"savetitle",title="章題"},{"jump",file="B.AST"}}}"#),
            ),
            ("b.ast".to_owned(), script(r#"ast={{{"return"}}}"#)),
        ]);

        assert_eq!(graph.nodes[0].title, "章題");
        assert_eq!(graph.edges.len(), 1);
    }

    #[test]
    fn explains_later_route_condition_with_original_choice_caption() {
        let graph = FlowGraph::from_scripts(vec![
            (
                "gamestart.ast".to_owned(),
                script(
                    r#"ast={{{"select",file="middle",exp="f.route=2",text="select"},lang="lang_00000"},text={[1]={select={ja={"右へ行く"}}}}}"#,
                ),
            ),
            (
                "middle.ast".to_owned(),
                script(r#"ast={{{"excall",file="ending",cond="f.route==2"}}}"#),
            ),
            ("ending.ast".to_owned(), script(r#"ast={{{"return"}}}"#)),
        ]);

        let edge = graph
            .edges
            .iter()
            .find(|edge| graph.nodes[edge.to].script == "ending.ast")
            .unwrap();
        assert_eq!(
            edge.label.as_deref(),
            Some("gamestart.ast「右へ行く」 (f.route==2)")
        );
    }

    #[test]
    fn marks_unconditional_jump_after_conditionals_as_fallback() {
        let graph = FlowGraph::from_scripts(vec![
            (
                "gamestart.ast".to_owned(),
                script(
                    r#"ast={{{"excall",file="a",cond="f.a==1"},{"excall",file="b",cond="f.b==1"},{"excall",file="fallback"}}}"#,
                ),
            ),
            ("a.ast".to_owned(), script(r#"ast={{{"return"}}}"#)),
            ("b.ast".to_owned(), script(r#"ast={{{"return"}}}"#)),
            ("fallback.ast".to_owned(), script(r#"ast={{{"return"}}}"#)),
        ]);

        let fallback = graph
            .edges
            .iter()
            .find(|edge| graph.nodes[edge.to].script == "fallback.ast")
            .unwrap();
        assert!(fallback.fallback);
    }

    #[test]
    fn uses_numbered_character_start_scripts_when_configured_start_is_absent() {
        let graph = FlowGraph::from_scripts(vec![
            (
                "01_route.ast".to_owned(),
                script(r#"ast={{{"excall",file="ending"}}}"#),
            ),
            ("ending.ast".to_owned(), script(r#"ast={{{"return"}}}"#)),
            (
                "start01.ast".to_owned(),
                script(r#"ast={{{"selback",file="01_route"},{"excall",file="01_route"}}}"#),
            ),
            (
                "start02.ast".to_owned(),
                script(r#"ast={{{"selback",file="02_route"},{"excall",file="02_route"}}}"#),
            ),
            (
                "02_route.ast".to_owned(),
                script(r#"ast={{{"excall",file="ending"}}}"#),
            ),
        ]);

        let depth = |name: &str| {
            graph
                .nodes
                .iter()
                .find(|node| node.script == name)
                .unwrap()
                .depth
        };
        assert_eq!(depth("start01.ast"), 0);
        assert_eq!(depth("start02.ast"), 0);
        assert_eq!(depth("01_route.ast"), 1);
        assert_eq!(depth("02_route.ast"), 1);
        assert_eq!(depth("ending.ast"), 2);
    }

    #[test]
    fn configured_start_takes_priority_over_numbered_start_scripts() {
        let graph = FlowGraph::from_scripts(vec![
            (
                "gamestart.ast".to_owned(),
                script(r#"ast={{{"excall",file="route"}}}"#),
            ),
            ("route.ast".to_owned(), script(r#"ast={{{"return"}}}"#)),
            ("start01.ast".to_owned(), script(r#"ast={{{"return"}}}"#)),
        ]);

        assert_eq!(graph.nodes[0].depth, 0);
        assert_eq!(graph.nodes[1].depth, 1);
        assert_eq!(graph.nodes[2].depth, 3);
    }
}
