//! Diagnostic CLI: extract, list and inspect Wolf RPG games.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use wolf_archive::{Archive, KeySpec, extract_game, known_key_name};

#[derive(Parser)]
#[command(name = "wolf-tool", about = "Inspect and extract Wolf RPG Editor games")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Extract a game folder (archives become plain folders) into DEST.
    Extract {
        game_dir: PathBuf,
        dest: PathBuf,
        /// Archive key string, when it cannot be detected.
        #[arg(long)]
        key: Option<String>,
    },
    /// List the files inside one .wolf archive.
    List {
        archive: PathBuf,
        #[arg(long)]
        key: Option<String>,
    },
    /// Show the archives of a game and their crypt versions.
    Info { game_dir: PathBuf },
}

fn key_spec(key: Option<String>) -> KeySpec {
    key.map_or(KeySpec::Auto, |k| KeySpec::KeyString(k.into_bytes()))
}

fn open(path: &Path, key: &KeySpec) -> Result<Archive> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    Archive::open(bytes, key).with_context(|| format!("opening {}", path.display()))
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    match Cli::parse().command {
        Command::Extract { game_dir, dest, key } => {
            let report = extract_game(&game_dir, &dest, &key_spec(key), &mut |name| eprintln!("extracting {name}"))
                .with_context(|| format!("extracting {}", game_dir.display()))?;
            println!(
                "{} archives, {} files, {:.1} MiB -> {}",
                report.archives(),
                report.files(),
                report.bytes() as f64 / (1024.0 * 1024.0),
                dest.display()
            );
            if report.encrypted_inner_files() > 0 {
                println!("warning: {} data files use unsupported inner encryption", report.encrypted_inner_files());
            }
        }
        Command::List { archive, key } => {
            let ar = open(&archive, &key_spec(key))?;
            for e in ar.entries() {
                println!("{}\t{}", e.path(), e.size());
            }
            println!("crypt_version={:#x}", ar.crypt_version());
        }
        Command::Info { game_dir } => {
            let data = game_dir.join("Data");
            let mut wolves: Vec<PathBuf> = std::fs::read_dir(&data)
                .with_context(|| format!("reading {}", data.display()))?
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("wolf")))
                .collect();
            wolves.sort();
            for w in wolves {
                let name = w.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                match open(&w, &KeySpec::Auto) {
                    Ok(ar) => {
                        let cv = ar.crypt_version();
                        let key = known_key_name(cv).unwrap_or("dx key");
                        println!("{name}\t{cv:#x}\t{key}\t{} files", ar.entries().len());
                    }
                    Err(e) => println!("{name}\tunsupported\t{e:#}"),
                }
            }
        }
    }
    Ok(())
}
