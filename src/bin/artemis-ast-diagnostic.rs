use anyhow::{Context, Result, bail};
use artemis_ast_runtime::{
    assets::AssetSource,
    diagnostic::{DiagnosticSummary, read_all_asts},
    gameselect::discover_games,
    pfs,
};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

const DEFAULT_LOG: &str = "ast-read-diagnostic.log";

fn main() {
    match run() {
        Ok(true) => {}
        Ok(false) => std::process::exit(1),
        Err(error) => {
            eprintln!("[ERROR] AST diagnostic initialization failed: {error:#}");
            std::process::exit(2);
        }
    }
}

fn run() -> Result<bool> {
    let options = Options::parse(env::args().skip(1))?;
    if options.help {
        print_help();
        return Ok(true);
    }

    let sources = if let Some(source) = options.source {
        vec![(
            source
                .file_stem()
                .and_then(|name| name.to_str())
                .unwrap_or("explicit")
                .to_owned(),
            source.clone(),
            if source.is_dir() {
                source
            } else {
                source
                    .parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                    .unwrap_or_else(|| Path::new("."))
                    .to_path_buf()
            },
        )]
    } else {
        discover_games(Path::new("."))?
            .into_iter()
            .map(|game| (game.name, game.asset_path, game.external_root))
            .collect::<Vec<_>>()
    };
    if sources.is_empty() {
        bail!("no games found; pass an unpacked directory/PFS path or provide gamepfs/<game>");
    }

    let mut output = String::new();
    let mut total = DiagnosticSummary::default();
    for (game, asset_path, external_root) in sources {
        append_line(
            &mut output,
            format!("[GAME] name={game:?} source={:?}", asset_path.display()),
        );
        let assets = match AssetSource::open_with_external_root(&asset_path, external_root) {
            Ok(assets) => assets,
            Err(error) => {
                total.errors += 1;
                append_line(
                    &mut output,
                    format!("[ERROR] game={game:?} failed to open asset source: {error:#}"),
                );
                continue;
            }
        };
        match read_all_asts(&assets) {
            Ok(report) => {
                add_summary(&mut total, report.summary);
                output.push_str(&report.render());
            }
            Err(error) => {
                total.errors += 1;
                append_line(
                    &mut output,
                    format!("[ERROR] game={game:?} diagnostic traversal failed: {error:#}"),
                );
            }
        }
    }
    append_line(
        &mut output,
        format!(
            "[TOTAL] scripts_found={} scripts_read={} commands_read={} errors={} warnings={} fallbacks={}",
            total.scripts_found,
            total.scripts_read,
            total.commands_read,
            total.errors,
            total.warnings,
            total.fallbacks
        ),
    );

    print!("{output}");
    fs::write(&options.log, output)
        .with_context(|| format!("failed to write diagnostic log {}", options.log.display()))?;
    eprintln!("[INFO] diagnostic log written to {}", options.log.display());
    Ok(total.errors == 0)
}

fn add_summary(total: &mut DiagnosticSummary, report: DiagnosticSummary) {
    total.scripts_found += report.scripts_found;
    total.scripts_read += report.scripts_read;
    total.commands_read += report.commands_read;
    total.errors += report.errors;
    total.warnings += report.warnings;
    total.fallbacks += report.fallbacks;
}

fn append_line(output: &mut String, line: impl AsRef<str>) {
    output.push_str(line.as_ref());
    output.push('\n');
}

struct Options {
    source: Option<PathBuf>,
    log: PathBuf,
    help: bool,
}

impl Options {
    fn parse(arguments: impl IntoIterator<Item = String>) -> Result<Self> {
        let mut source = None;
        let mut log = PathBuf::from(DEFAULT_LOG);
        let mut help = false;
        let mut arguments = arguments.into_iter();
        while let Some(argument) = arguments.next() {
            match argument.as_str() {
                "-h" | "--help" => help = true,
                "--log" => {
                    let path = arguments
                        .next()
                        .context("--log requires an output file path")?;
                    log = PathBuf::from(path);
                }
                _ if argument.starts_with('-') => bail!("unknown option: {argument}"),
                _ if source.is_none() => {
                    let path = PathBuf::from(argument);
                    anyhow::ensure!(
                        path.is_dir() || pfs::is_archive_path(&path),
                        "source must be an unpacked asset directory or PFS archive: {}",
                        path.display()
                    );
                    source = Some(path);
                }
                _ => bail!("only one asset source may be specified"),
            }
        }
        Ok(Self { source, log, help })
    }
}

fn print_help() {
    println!(
        "Artemis AST headless diagnostic reader\n\n\
         Usage:\n  artemis-ast-diagnostic [SOURCE] [--log FILE]\n\n\
         Without SOURCE, every game discovered under gamepfs is scanned.\n\
         SOURCE may be an unpacked asset directory or a root.pfs archive.\n\
         No renderer or game window is initialized. All AST read/parse errors,\n\
         unsupported commands, missing targets, and compatibility fallbacks are logged.\n\
         Default log: {DEFAULT_LOG}"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_explicit_source_and_log() {
        let root = std::env::temp_dir();
        let options = Options::parse([
            root.display().to_string(),
            "--log".to_owned(),
            "custom.log".to_owned(),
        ])
        .unwrap();

        assert_eq!(options.source.as_deref(), Some(root.as_path()));
        assert_eq!(options.log, Path::new("custom.log"));
    }

    #[test]
    fn rejects_unknown_options() {
        assert!(Options::parse(["--render".to_owned()]).is_err());
    }
}
