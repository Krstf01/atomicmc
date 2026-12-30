//! `atomic-server plugin`: create, build and check plugins.

use crate::layout::Result;
use atomic_core::layout::Layout;
use clap::Subcommand;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const TARGET: &str = "wasm32-unknown-unknown";
const REPOSITORY: &str = "https://github.com/matyas-toth/atomicmc";

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Create a new plugin with a command, an event handler and a test
    New {
        /// Lower case letters, digits, - and _
        name: String,
        /// Folder to create it in
        #[arg(long, default_value = ".")]
        path: PathBuf,
        /// Use the SDK from a local copy of the AtomicMC repository
        #[arg(long, value_name = "REPOSITORY")]
        sdk: Option<PathBuf>,
    },
    /// Build the plugin in a folder and put it into a plugins folder of a server
    Build {
        /// Folder with the Cargo.toml of the plugin
        #[arg(default_value = ".")]
        path: PathBuf,
        /// The plugins folder to copy the finished file to
        #[arg(long)]
        to: Option<PathBuf>,
    },
    /// Load a plugin, run its setup, and print what it registers as JSON
    Check {
        file: PathBuf,
        /// The [plugin.<name>.config] to try, as JSON
        #[arg(long, default_value = "{}")]
        config: String,
    },
}

pub fn run(command: Command) -> Result<()> {
    match command {
        Command::New { name, path, sdk } => new(&name, &path, sdk.as_deref()),
        Command::Build { path, to } => build(&path, to.as_deref()),
        Command::Check { file, config } => check(&file, &config),
    }
}

/// Where a new plugin gets the SDK from: the version of this server, so that both fit.
fn dependency(krate: &str, sdk: Option<&Path>) -> Result<String> {
    if let Some(sdk) = sdk {
        let path = sdk.join("crates").join(krate);
        let path = fs::canonicalize(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let path = path.display().to_string().replace('\\', "/");
        return Ok(format!("{krate} = {{ path = \"{}\" }}", path.trim_start_matches("//?/")));
    }
    let version = match option_env!("ATOMIC_BUILD") {
        Some(_) => format!("tag = \"{}\"", *crate::VERSION),
        None => "branch = \"master\"".into(),
    };
    Ok(format!("{krate} = {{ git = \"{REPOSITORY}\", {version} }}"))
}

fn new(name: &str, path: &Path, sdk: Option<&Path>) -> Result<()> {
    let valid = name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'));
    if !valid || !name.as_bytes().first().is_some_and(u8::is_ascii_lowercase) {
        return Err("The name of a plugin has lower case letters, digits, - and _, and begins with a letter".into());
    }
    let folder = path.join(name);
    if folder.exists() {
        return Err(format!("{} exists already", folder.display()).into());
    }
    let fill = |text: &str| -> Result<String> {
        Ok(text
            .replace("{{name}}", name)
            .replace("{{file}}", &name.replace('-', "_"))
            .replace("{{sdk}}", &dependency("atomic-sdk", sdk)?)
            .replace("{{test}}", &dependency("atomic-test", sdk)?))
    };
    for (file, text) in [
        ("Cargo.toml", include_str!("../template/Cargo.toml.txt")),
        (".cargo/config.toml", include_str!("../template/config.toml.txt")),
        (".gitignore", "/target\n"),
        ("src/lib.rs", include_str!("../template/lib.rs.txt")),
        ("tests/play.rs", include_str!("../template/play.rs.txt")),
        ("README.md", include_str!("../template/README.md.txt")),
        ("AGENTS.md", include_str!("../template/AGENTS.md.txt")),
    ] {
        let to = folder.join(file);
        fs::create_dir_all(to.parent().unwrap_or(&folder))?;
        fs::write(&to, fill(text)?)?;
    }
    let shown = folder.display().to_string().replace('\\', "/");
    println!("Created {shown}. Next:");
    println!("  cd {shown}");
    println!("  atomic-server plugin build        # needs `rustup target add {TARGET}` once");
    println!("  cargo test                        # needs ATOMIC_SERVER, the path of this program");
    println!("The README there says how to put it on a server.");
    Ok(())
}

fn build(path: &Path, to: Option<&Path>) -> Result<()> {
    let output = std::process::Command::new("cargo")
        .args(["build", "--release", "--target", TARGET, "--message-format", "json-render-diagnostics"])
        .current_dir(path)
        .stderr(std::process::Stdio::inherit())
        .output()
        .map_err(|e| format!("cannot run cargo: {e}. Install Rust from https://rustup.rs"))?;
    if !output.status.success() {
        return Err(format!("cargo could not build it. If the target is missing: rustup target add {TARGET}").into());
    }
    let built = String::from_utf8_lossy(&output.stdout);
    let files = built
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter(|m| m["reason"] == "compiler-artifact")
        .flat_map(|m| m["filenames"].as_array().cloned().unwrap_or_default())
        .filter_map(|f| f.as_str().filter(|f| f.ends_with(".wasm") && !f.contains("deps")).map(PathBuf::from));
    let files: Vec<PathBuf> = files.collect();
    if files.is_empty() {
        return Err("cargo made no .wasm file. Cargo.toml needs [lib] with crate-type = [\"cdylib\"]".into());
    }
    for file in files {
        load(&file, &serde_json::Value::Object(Default::default()), false)?;
        // Cargo writes _ for -, but the configuration has the name of the package.
        let name = file.file_stem().and_then(|s| s.to_str()).unwrap_or("plugin").replace('_', "-");
        match to {
            Some(folder) => {
                let to = folder.join(format!("{name}.wasm"));
                fs::create_dir_all(folder)?;
                fs::copy(&file, &to)?;
                println!("{}", to.display());
            }
            None => println!("{}", file.display()),
        }
    }
    Ok(())
}

/// Try a plugin on an empty server. With `setup`, everything it does at the start has to work as well.
fn load(file: &Path, config: &serde_json::Value, setup: bool) -> Result<serde_json::Value> {
    let name = file.file_stem().and_then(|s| s.to_str()).unwrap_or("plugin").replace('_', "-").to_ascii_lowercase();
    let wasm = fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    atomic_core::plugins::background::examine(&wasm, &name, config, setup).map_err(|e| format!("{}: {e}", file.display()).into())
}

fn check(file: &Path, config: &str) -> Result<()> {
    let config = serde_json::from_str(config).map_err(|e| format!("--config: {e}"))?;
    println!("{}", serde_json::to_string_pretty(&load(file, &config, true)?)?);
    Ok(())
}

/// Load the plugins again whenever one of their files is another one.
pub fn watch(layout: &std::sync::Arc<Layout>) {
    type Stamp = Vec<(PathBuf, Option<(SystemTime, u64)>)>;
    let look = || -> Stamp {
        let stamp = |path: &PathBuf| fs::metadata(path).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
        layout.plugins.set().plugins.iter().map(|p| (p.config.file.clone(), stamp(&p.config.file))).collect()
    };
    let mut loaded = look();
    let mut last = loaded.clone();
    loop {
        std::thread::sleep(Duration::from_millis(300));
        let now = look();
        // `plugins load` and `plugins unload` are no other files.
        if now.iter().map(|f| &f.0).ne(last.iter().map(|f| &f.0)) {
            loaded.clone_from(&now);
            last = now;
            continue;
        }
        // Wait until whoever writes the file is done.
        if now != loaded && now == last {
            loaded = now.clone();
            if let Err(e) = layout.reload_plugins() {
                tracing::error!("The plugins that run stay. {e}");
            }
        }
        last = now;
    }
}
