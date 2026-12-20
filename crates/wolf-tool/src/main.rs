//! CLI: extract, list and inspect Wolf RPG games; manage the game library and sources.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use wolf_archive::{Archive, KeySpec, extract_game, known_key_name};

mod library_cmd;

#[derive(Parser)]
#[command(name = "wolf-tool", about = "Inspect and extract Wolf RPG Editor games")]
struct Cli {
    /// Game library folder (default: the user data folder's yellow-wolf/games).
    #[arg(long, global = true)]
    library: Option<PathBuf>,
    /// Folder with source plugins (`<id>.toml` + `<id>.wasm`); repeatable.
    #[arg(long, global = true)]
    plugins: Vec<PathBuf>,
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
    /// Show a game's archives (crypt versions) and, for an extracted game, its project data.
    Info { game_dir: PathBuf },
    /// Draw a whole map of an extracted game to a PNG file.
    Render {
        game_dir: PathBuf,
        /// Map id (row of the system database's map table).
        #[arg(long)]
        map: u32,
        #[arg(long)]
        out: PathBuf,
    },
    /// Print the commands of a common event or of every event of a map.
    Events {
        game_dir: PathBuf,
        /// Common event id.
        #[arg(long, conflicts_with = "map", required_unless_present = "map")]
        common: Option<u32>,
        /// Map id (row of the system database's map table).
        #[arg(long)]
        map: Option<u32>,
    },
    /// List the source plugins found.
    Sources,
    /// List the games a source offers.
    Catalog {
        source: String,
        #[arg(long, default_value_t = 0)]
        page: u32,
    },
    /// List the downloadable files of a source's game.
    Files { source: String, game: String },
    /// Install a game from a folder, .zip, .7z or URL, or from a source with --source and --game.
    Install {
        /// Folder, archive or http(s) URL.
        #[arg(required_unless_present = "source", conflicts_with = "source")]
        target: Option<String>,
        /// Source plugin id.
        #[arg(long, requires = "game")]
        source: Option<String>,
        /// Game id within the source (for itch, the game page URL).
        #[arg(long, requires = "source")]
        game: Option<String>,
        /// File id within the game (default: the Windows .zip/.7z).
        #[arg(long, requires = "source")]
        file: Option<String>,
        /// Archive key string, when it cannot be detected.
        #[arg(long)]
        key: Option<String>,
        /// Cover image URL (https).
        #[arg(long)]
        cover: Option<String>,
    },
    /// List the installed games.
    Games,
    /// Remove an installed game.
    Remove { id: String },
}

fn render_map(game_dir: &Path, id: u32, out: &Path) -> Result<()> {
    use wolf_runtime::Files;
    let fs = wolf_vfs::GameFs::open(game_dir).with_context(|| format!("opening {}", game_dir.display()))?;
    let project = wolf_data::Project::load(|path| Files::read(&fs, path)).context("loading project data")?;
    let file = project.map_file(id).with_context(|| format!("map {id} is not set"))?;
    let bytes = Files::read(&fs, file).with_context(|| format!("map {id}: {file} not found"))?;
    let map = wolf_data::Map::from_bytes(&bytes).with_context(|| format!("map {id}: parsing {file}"))?;
    let tileset = project
        .tilesets
        .get(map.tileset_id as usize)
        .with_context(|| format!("map {id}: tileset {} missing", map.tileset_id))?;
    let tiles = wolf_runtime::TileMap::new(&map, tileset, &fs, &mut wolf_runtime::Images::default());
    let img = tiles.render_all().with_context(|| format!("map {id} is empty"))?;
    img.save_png(out).with_context(|| format!("writing {}", out.display()))?;
    println!("map {id} ({file}): {}x{} tiles -> {}", map.width, map.height, out.display());
    Ok(())
}

fn print_commands(commands: &[wolf_data::Command]) {
    for c in commands {
        let pad = usize::from(c.indent) * 2 + 2;
        println!("{:pad$}[{}] {:?} {:?}", "", c.code, c.args, c.strings);
    }
}

fn dump_events(game_dir: &Path, common: Option<u32>, map: Option<u32>) -> Result<()> {
    use wolf_runtime::Files;
    let fs = wolf_vfs::GameFs::open(game_dir).with_context(|| format!("opening {}", game_dir.display()))?;
    let project = wolf_data::Project::load(|path| Files::read(&fs, path)).context("loading project data")?;
    if let Some(id) = common {
        let ce = project.common_events.iter().find(|e| e.id == id).with_context(|| format!("no common event {id}"))?;
        let c = ce.condition;
        println!("common event {} {:?}: trigger {:?} (var {} op {} value {}), args {}+{}, returns {:?}",
            ce.id, ce.name, ce.trigger, c.var, c.op, c.value, ce.num_args, ce.str_args, ce.return_var);
        print_commands(&ce.commands);
    }
    if let Some(id) = map {
        let file = project.map_file(id).with_context(|| format!("map {id} is not set"))?;
        let bytes = Files::read(&fs, file).with_context(|| format!("map {id}: {file} not found"))?;
        let map = wolf_data::Map::from_bytes(&bytes).with_context(|| format!("map {id}: parsing {file}"))?;
        for ev in &map.events {
            println!("event {} {:?} at {},{}", ev.id, ev.name, ev.x, ev.y);
            for (i, page) in ev.pages.iter().enumerate() {
                println!(" page {i}: trigger {:?} graphic {:?} conditions {:?}", page.trigger, page.graphic, page.conditions);
                print_commands(&page.commands);
            }
        }
    }
    Ok(())
}

fn key_spec(key: Option<String>) -> KeySpec {
    key.map_or(KeySpec::Auto, |k| KeySpec::KeyString(k.into_bytes()))
}

fn open(path: &Path, key: &KeySpec) -> Result<Archive> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    Archive::open(bytes, key).with_context(|| format!("opening {}", path.display()))
}

fn print_project(fs: &wolf_vfs::GameFs) -> Result<()> {
    let project = wolf_data::Project::load(|path| fs.read(&format!("Data/{path}")).ok())
        .context("loading project data")?;
    let maps = fs
        .resolve("Data/MapData")
        .and_then(|dir| std::fs::read_dir(dir).ok())
        .map_or(0, |entries| {
            entries
                .filter_map(Result::ok)
                .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("mps")))
                .count()
        });
    println!("title: {}", project.info.title);
    println!("font: {}", project.info.font);
    println!("text: {}", if project.info.utf8 { "UTF-8" } else { "Shift-JIS" });
    println!(
        "databases: {} / {} / {} types (user / changeable / system)",
        project.database.types.len(),
        project.cdatabase.types.len(),
        project.sysdatabase.types.len()
    );
    println!("common events: {}", project.common_events.len());
    println!("tilesets: {}", project.tilesets.len());
    println!("maps: {maps}");
    Ok(())
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "warn".into()))
        .init();
    let cli = Cli::parse();
    let places = wolf_sources::Places { library: cli.library, plugins: cli.plugins };
    match cli.command {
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
                println!("note: {} data files keep their inner encryption (decrypted when loaded)", report.encrypted_inner_files());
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
            let fs = wolf_vfs::GameFs::open(&game_dir).with_context(|| format!("opening {}", game_dir.display()))?;
            if fs.resolve("Data/BasicData/Game.dat").is_some() {
                print_project(&fs)?;
            }
        }
        Command::Render { game_dir, map, out } => render_map(&game_dir, map, &out)?,
        Command::Events { game_dir, common, map } => dump_events(&game_dir, common, map)?,
        Command::Sources => library_cmd::sources(&places),
        Command::Catalog { source, page } => library_cmd::catalog(&places, &source, page)?,
        Command::Files { source, game } => library_cmd::files(&places, &source, &game)?,
        Command::Install { target, source, game, file, key, cover } => match (target, source, game) {
            (Some(target), _, _) => library_cmd::install_target(&places, &target, &key_spec(key), cover)?,
            (None, Some(source), Some(game)) => library_cmd::install_source(&places, &source, &game, file, &key_spec(key), cover)?,
            _ => anyhow::bail!("give a path or URL, or --source and --game"),
        },
        Command::Games => library_cmd::games(&places)?,
        Command::Remove { id } => library_cmd::remove(&places, &id)?,
    }
    Ok(())
}
