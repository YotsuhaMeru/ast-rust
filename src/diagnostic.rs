use crate::{assets::AssetSource, ast::Script};
use anyhow::{Context, Result};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DiagnosticSummary {
    pub scripts_found: usize,
    pub scripts_read: usize,
    pub commands_read: usize,
    pub errors: usize,
    pub warnings: usize,
    pub fallbacks: usize,
}

#[derive(Debug, Default)]
pub struct DiagnosticReport {
    pub summary: DiagnosticSummary,
    pub lines: Vec<String>,
}

impl DiagnosticReport {
    pub fn is_success(&self) -> bool {
        self.summary.errors == 0
    }

    pub fn render(&self) -> String {
        let mut output = self.lines.join("\n");
        if !output.is_empty() {
            output.push('\n');
        }
        output.push_str(&format!(
            "[SUMMARY] scripts_found={} scripts_read={} commands_read={} errors={} warnings={} fallbacks={}\n",
            self.summary.scripts_found,
            self.summary.scripts_read,
            self.summary.commands_read,
            self.summary.errors,
            self.summary.warnings,
            self.summary.fallbacks
        ));
        output
    }

    fn info(&mut self, message: impl AsRef<str>) {
        self.lines.push(format!("[INFO] {}", message.as_ref()));
    }

    fn error(&mut self, message: impl AsRef<str>) {
        self.summary.errors += 1;
        self.lines.push(format!("[ERROR] {}", message.as_ref()));
    }

    fn warning(&mut self, message: impl AsRef<str>) {
        self.summary.warnings += 1;
        self.lines.push(format!("[WARN] {}", message.as_ref()));
    }

    fn fallback(&mut self, message: impl AsRef<str>) {
        self.summary.fallbacks += 1;
        self.lines.push(format!("[FALLBACK] {}", message.as_ref()));
    }
}

pub fn read_all_asts(assets: &AssetSource) -> Result<DiagnosticReport> {
    let names = assets
        .list_all_scripts()
        .context("failed to enumerate all AST scripts")?;
    let launcher_scripts = assets
        .list_scripts()
        .context("failed to enumerate launcher AST scripts")?
        .into_iter()
        .map(|name| name.to_ascii_lowercase())
        .collect::<HashSet<_>>();
    let available = names
        .iter()
        .map(|name| normalize_script_name(assets, name))
        .collect::<HashSet<_>>();
    let mut report = DiagnosticReport::default();
    report.summary.scripts_found = names.len();
    report.info(format!(
        "source={:?} game={:?} script_path={:?} extension={:?}",
        assets.description(),
        assets.config().game_title,
        assets.config().script_path,
        assets.config().script_extension
    ));

    for name in names {
        let path = assets.config().script_asset(&name);
        if !launcher_scripts.contains(&name.to_ascii_lowercase()) {
            report.fallback(format!(
                "script={name:?} launcher-hidden AST included by diagnostic traversal"
            ));
        }
        let source = match assets.read_string(&path) {
            Ok(source) => source,
            Err(error) => {
                report.error(format!("script={name:?} read failed: {error:#}"));
                continue;
            }
        };
        let script = match Script::load_source(&source, &path) {
            Ok(script) => script,
            Err(_error) if is_pack_module(assets, &name) => {
                report.summary.scripts_read += 1;
                report.fallback(format!(
                    "script={name:?} data-only pack module read without execution traversal"
                ));
                continue;
            }
            Err(error) => {
                report.error(format!("script={name:?} parse/structure failed: {error:#}"));
                continue;
            }
        };
        report.summary.scripts_read += 1;
        inspect_script(&mut report, assets, &available, &name, &script);
    }
    Ok(report)
}

fn inspect_script(
    report: &mut DiagnosticReport,
    assets: &AssetSource,
    available: &HashSet<String>,
    script_name: &str,
    script: &Script,
) {
    let mut command_counts = BTreeMap::<&str, usize>::new();
    for (block_index, block) in script.blocks.iter().enumerate() {
        if block.language_key.is_none() && script.dialogue_for_block(block_index).is_some() {
            report.fallback(format!(
                "script={script_name:?} block={} dialogue uses block-position language lookup",
                block_index + 1
            ));
        }
        let localized_choices = script.choices_for_block(block_index);
        let mut choice_number = 0usize;
        let mut preceding_conditional_excall = false;
        for (command_index, command) in block.commands.iter().enumerate() {
            report.summary.commands_read += 1;
            *command_counts.entry(&command.name).or_default() += 1;
            let location = format!(
                "script={script_name:?} block={} command={} name={:?}",
                block_index + 1,
                command_index + 1,
                command.name
            );

            if !is_runtime_command(command) {
                report.warning(format!(
                    "{location} arguments={:?} unsupported command will use runtime ignore fallback",
                    command.arguments
                ));
                report.fallback(format!("{location} ignored to preserve scenario flow"));
            } else if matches!(
                command.name.as_str(),
                "user" | "exdlg" | "ntclear" | "cacheclear"
            ) || (command.name == "ex" && command.string("func") == Some("tweet"))
            {
                report.fallback(format!(
                    "{location} compatibility no-op used because native Lua/UI state is unavailable"
                ));
            }

            if command.is_choice_option() {
                choice_number += 1;
                let direct_caption = command.string("text").filter(|text| *text != "select");
                let localized_caption =
                    localized_choices.and_then(|items| items.get(choice_number - 1));
                if localized_caption.is_none() {
                    if let Some(caption) = direct_caption {
                        report.fallback(format!(
                            "{location} choice {choice_number} uses direct AST caption {caption:?}"
                        ));
                    } else {
                        let destination = command
                            .string("file")
                            .or_else(|| command.string("label"))
                            .unwrap_or("<choice number>");
                        report.fallback(format!(
                            "{location} choice {choice_number} uses destination caption {destination:?}"
                        ));
                    }
                }
            }

            if matches!(
                command.name.as_str(),
                "jump" | "excall" | "selback" | "select"
            ) {
                if let Some(file) = command.string("file") {
                    let virtual_selback = command.name == "selback" && file == "scene";
                    let target = normalize_script_name(assets, file);
                    if !virtual_selback && !available.contains(&target) {
                        report.warning(format!(
                            "{location} target script {file:?} was not found in the AST corpus"
                        ));
                    }
                } else if let Some(label) = command.string("label")
                    && !script.labels.contains_key(label)
                {
                    report.warning(format!(
                        "{location} target label {label:?} was not found in the script"
                    ));
                }
            }

            if command.name == "excall" {
                if command.string("cond").is_none() && preceding_conditional_excall {
                    report.fallback(format!(
                        "{location} unconditional excall is the branch fallback"
                    ));
                }
                preceding_conditional_excall |= command.string("cond").is_some();
            }
        }
    }
    let inventory = command_counts
        .into_iter()
        .map(|(name, count)| format!("{name}:{count}"))
        .collect::<Vec<_>>()
        .join(",");
    report.info(format!(
        "script={script_name:?} blocks={} commands=[{inventory}] status=ok",
        script.blocks.len()
    ));
}

fn is_pack_module(assets: &AssetSource, name: &str) -> bool {
    name.eq_ignore_ascii_case(&format!("pack{}", assets.config().script_extension))
}

fn normalize_script_name(assets: &AssetSource, name: &str) -> String {
    let name = name.replace('\\', "/");
    let name = name.rsplit('/').next().unwrap_or(&name);
    assets.config().script_name(name).to_ascii_lowercase()
}

fn is_runtime_command(command: &crate::ast::Command) -> bool {
    (command.name == "ex" && matches!(command.string("func"), Some("wait" | "tweet")))
        || matches!(
            command.name.as_str(),
            "text"
                | "bg"
                | "fg"
                | "fgf"
                | "fgact"
                | "cgact"
                | "quake"
                | "flash"
                | "trans"
                | "extrans"
                | "colortone"
                | "movie"
                | "brandlogo"
                | "staffroll"
                | "wait"
                | "eval"
                | "scene"
                | "sceneend"
                | "exdlg"
                | "savetitle"
                | "ntclear"
                | "cacheclear"
                | "addbtn"
                | "keyskip"
                | "skipstop"
                | "line"
                | "cgdel"
                | "bgm"
                | "bgm_fade"
                | "bgmfade"
                | "se"
                | "lvo"
                | "vo2"
                | "sysvo"
                | "vostop"
                | "select"
                | "excall"
                | "selback"
                | "jump"
                | "msgoff"
                | "msgon"
                | "user"
                | "return"
                | "title"
                | "タイトル"
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, path::PathBuf};

    fn fixture(files: &[(&str, &str)]) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "artemis-diagnostic-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("script")).unwrap();
        for (name, source) in files {
            fs::write(root.join("script").join(name), source).unwrap();
        }
        root
    }

    #[test]
    fn continues_after_errors_and_logs_all_fallback_classes() {
        let root = fixture(&[
            (
                "gamestart.ast",
                r#"ast={{{"text"},{"mystery"},{"ex",func="unknown"},{"select",file="missing",text="select"},{"excall",file="route",cond="f.a==1"},{"excall",file="route"}},text={[1]={ja={{"line"}}}}}"#,
            ),
            ("route.ast", r#"ast={{{"return"}}}"#),
            ("brandlogo.ast", "not valid"),
        ]);
        let assets = AssetSource::open(&root).unwrap();

        let report = read_all_asts(&assets).unwrap();
        let rendered = report.render();

        assert_eq!(report.summary.scripts_found, 3);
        assert_eq!(report.summary.scripts_read, 2);
        assert_eq!(report.summary.errors, 1);
        assert!(report.summary.fallbacks >= 4);
        assert!(rendered.contains("launcher-hidden AST"));
        assert!(rendered.contains("block-position language lookup"));
        assert!(rendered.contains("destination caption"));
        assert!(rendered.contains("branch fallback"));
        assert!(rendered.contains("arguments=Table"));
        assert!(rendered.contains("unsupported command"));
        assert!(rendered.contains("target script \"missing\" was not found"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn recognizes_native_ex_variants_and_virtual_scene_return() {
        let root = fixture(&[(
            "gamestart.ast",
            r#"ast={{{"ex",func="wait",time=2000},{"ex",func="tweet",mode=0},{"selback",file="scene"}}}"#,
        )]);
        let assets = AssetSource::open(&root).unwrap();

        let report = read_all_asts(&assets).unwrap();
        let rendered = report.render();

        assert_eq!(report.summary.warnings, 0);
        assert!(!rendered.contains("unsupported command"));
        assert!(!rendered.contains("target script \"scene\" was not found"));
        assert!(rendered.contains("compatibility no-op"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reads_data_only_pack_module_without_weakening_script_validation() {
        let root = fixture(&[
            ("gamestart.ast", r#"ast={{{"return"}}}"#),
            ("pack.ast", "ast={bgm={title=\"theme\"}}"),
            ("broken.ast", "ast={bgm={title=\"not executable\"}}"),
        ]);
        let assets = AssetSource::open(&root).unwrap();

        let report = read_all_asts(&assets).unwrap();
        let rendered = report.render();

        assert_eq!(report.summary.scripts_found, 3);
        assert_eq!(report.summary.scripts_read, 2);
        assert_eq!(report.summary.commands_read, 1);
        assert_eq!(report.summary.errors, 1);
        assert!(rendered.contains("data-only pack module"));
        assert!(rendered.contains("script=\"broken.ast\" parse/structure failed"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn valid_corpus_reports_success() {
        let root = fixture(&[("gamestart.ast", r#"ast={{{"return"}}}"#)]);
        let assets = AssetSource::open(&root).unwrap();

        let report = read_all_asts(&assets).unwrap();

        assert!(report.is_success());
        assert_eq!(report.summary.scripts_read, 1);
        fs::remove_dir_all(root).unwrap();
    }
}
