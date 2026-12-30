//! Skins for NPCs. Clients only show those that Mojang has signed: the ones of players as they are, and images after
//! mineskin.org has put them on an account. What was found once stays in `state/skins`.

use parking_lot::Mutex;
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

/// Everybody sees their own skin.
pub const VIEWER: &str = "viewer";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Skin {
    /// The name or address it was made from, for whoever looks into the folder.
    pub from: String,
    pub value: String,
    pub signature: String,
}

type Done = Box<dyn FnOnce(Result<Arc<Skin>, String>) + Send>;

struct Job {
    file: PathBuf,
    source: String,
    slim: bool,
    /// Even if it is known already.
    anew: bool,
    done: Done,
}

static KNOWN: LazyLock<Mutex<FxHashMap<PathBuf, Arc<Skin>>>> = LazyLock::new(Mutex::default);
static JOBS: LazyLock<Mutex<Option<Sender<Job>>>> = LazyLock::new(Mutex::default);

/// What is wrong is not asked for again so soon.
const PATIENCE: Duration = Duration::from_secs(300);

/// Whether this can be a skin.
pub fn check(v: &str) -> Result<String, String> {
    let name = (1..=16).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    let address =
        (v.starts_with("https://") || v.starts_with("http://")) && v.len() <= 1000 && !v.contains(char::is_whitespace);
    if name || address {
        Ok(v.into())
    } else {
        Err(format!(
            "A skin is the name of a player, the address of an image such as https://…/skin.png, or {VIEWER}, not {v}"
        ))
    }
}

pub fn is_address(source: &str) -> bool {
    source.contains("://")
}

fn file(root: &Path, source: &str, slim: bool) -> PathBuf {
    let key = if is_address(source) { format!("{source}\n{slim}") } else { source.to_ascii_lowercase() };
    root.join("state/skins").join(format!("{:016x}.json", xxhash_rust::xxh3::xxh3_64(key.as_bytes())))
}

fn look_up(file: &Path) -> Option<Arc<Skin>> {
    if let Some(skin) = KNOWN.lock().get(file) {
        return Some(skin.clone());
    }
    let skin: Arc<Skin> = Arc::new(serde_json::from_slice(&std::fs::read(file).ok()?).ok()?);
    KNOWN.lock().insert(file.into(), skin.clone());
    Some(skin)
}

/// A skin that was found before.
pub fn known(root: &Path, source: &str, slim: bool) -> Option<Arc<Skin>> {
    look_up(&file(root, source, slim))
}

/// Find a skin beside the game. One after the other, because those who are asked do not like haste.
pub fn find(root: &Path, source: &str, slim: bool, anew: bool, done: Done) {
    let mut jobs = JOBS.lock();
    let sender = jobs.get_or_insert_with(|| {
        let (sender, work) = channel::<Job>();
        let run = move || {
            let mut failed: FxHashMap<PathBuf, (Instant, String)> = FxHashMap::default();
            let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(60))
                .user_agent(concat!("AtomicMC/", env!("CARGO_PKG_VERSION")))
                .build();
            for job in work {
                let known = look_up(&job.file).filter(|_| !job.anew);
                let recent =
                    failed.get(&job.file).filter(|f| !job.anew && f.0.elapsed() < PATIENCE).map(|f| f.1.clone());
                let found = match (known, recent, &runtime, &client) {
                    (Some(skin), ..) => Ok(skin),
                    (_, Some(why), ..) => Err(why),
                    (_, _, Ok(runtime), Ok(client)) => {
                        runtime.block_on(ask(client, &job.source, job.slim)).map(|(value, signature)| {
                            let skin = Arc::new(Skin { from: job.source.clone(), value, signature });
                            let kept = serde_json::to_vec_pretty(&*skin).map_err(|e| e.to_string());
                            if let Err(why) =
                                kept.and_then(|text| crate::disk::replace(&job.file, &text).map_err(|e| e.to_string()))
                            {
                                tracing::error!("Could not keep a skin in {}: {why}", job.file.display());
                            }
                            KNOWN.lock().insert(job.file.clone(), skin.clone());
                            skin
                        })
                    }
                    _ => Err("there is no way into the internet".into()),
                };
                if let Err(why) = &found {
                    failed.insert(job.file.clone(), (Instant::now(), why.clone()));
                }
                (job.done)(found);
            }
        };
        if let Err(e) = std::thread::Builder::new().name("atomic-skins".into()).spawn(run) {
            tracing::error!("Could not start a thread to find skins: {e}");
        }
        sender
    });
    let _ = sender.send(Job { file: file(root, source, slim), source: source.into(), slim, anew, done });
}

/// Where to ask; another address is for tests and for those who have such a service of their own.
fn service(variable: &str, usual: &str) -> String {
    std::env::var(variable)
        .ok()
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| usual.into())
        .trim_end_matches('/')
        .to_string()
}

#[derive(Deserialize)]
struct Profile {
    id: String,
    #[serde(default)]
    properties: Vec<Property>,
}

#[derive(Deserialize)]
struct Property {
    name: String,
    value: String,
    signature: Option<String>,
}

/// Only what went wrong, without the address, which can have a key in it.
fn trouble(who: &str) -> impl Fn(reqwest::Error) -> String + '_ {
    move |e| {
        let why = if e.is_timeout() {
            "takes too long to answer"
        } else if e.is_connect() {
            "cannot be reached"
        } else {
            "gives an answer nobody understands"
        };
        format!("{who} {why}")
    }
}

async fn ask(client: &reqwest::Client, source: &str, slim: bool) -> Result<(String, String), String> {
    if is_address(source) { ask_mineskin(client, source, slim).await } else { ask_mojang(client, source).await }
}

async fn ask_mojang(client: &reqwest::Client, name: &str) -> Result<(String, String), String> {
    let mojang = trouble("Mojang");
    let first = service("ATOMICMC_PROFILES_URL", "https://api.mojang.com/users/profiles/minecraft");
    let mut answer = client.get(format!("{first}/{name}")).send().await.map_err(&mojang)?;
    if answer.status() == 403 {
        // It does that now and then, and the other address does not.
        answer = client
            .get(format!("https://api.minecraftservices.com/minecraft/profile/lookup/name/{name}"))
            .send()
            .await
            .map_err(&mojang)?;
    }
    let profile: Profile = match answer.status().as_u16() {
        200 => answer.json().await.map_err(&mojang)?,
        204 | 404 => return Err(format!("there is no player {name}")),
        429 => return Err("Mojang was asked too often. Try again in some minutes".into()),
        code => return Err(format!("Mojang answers with {code}")),
    };
    let second = service("ATOMICMC_SESSIONS_URL", "https://sessionserver.mojang.com/session/minecraft/profile");
    let answer = client.get(format!("{second}/{}?unsigned=false", profile.id)).send().await.map_err(&mojang)?;
    let profile: Profile = match answer.status().as_u16() {
        200 => answer.json().await.map_err(&mojang)?,
        429 => return Err("Mojang was asked too often. Try again in some minutes".into()),
        code => return Err(format!("Mojang answers with {code}")),
    };
    let textures = profile.properties.into_iter().find(|p| p.name == "textures");
    textures.and_then(|p| Some((p.value, p.signature?))).ok_or_else(|| format!("{name} has no skin"))
}

async fn ask_mineskin(client: &reqwest::Client, url: &str, slim: bool) -> Result<(String, String), String> {
    let mineskin = trouble("mineskin.org");
    let address = service("ATOMICMC_MINESKIN_URL", "https://api.mineskin.org");
    let mut body = serde_json::json!({ "url": url, "visibility": 1, "name": "" });
    if slim {
        body["variant"] = "slim".into();
    }
    for last in [false, false, true] {
        let mut question = client.post(format!("{address}/generate/url")).json(&body);
        if let Some(key) = std::env::var("ATOMICMC_MINESKIN_KEY").ok().filter(|k| !k.is_empty()) {
            question = question.bearer_auth(key);
        }
        let answer = question.send().await.map_err(&mineskin)?;
        let code = answer.status().as_u16();
        let answer: serde_json::Value = answer.json().await.map_err(&mineskin)?;
        if code == 429 && !last {
            let wait = answer.pointer("/delayInfo/millis").and_then(serde_json::Value::as_u64).unwrap_or(10_000);
            tokio::time::sleep(Duration::from_millis(wait.clamp(500, 60_000))).await;
            continue;
        }
        let text = |path: &str| answer.pointer(path).and_then(serde_json::Value::as_str).map(String::from);
        return match (text("/data/texture/value"), text("/data/texture/signature")) {
            (Some(value), Some(signature)) => Ok((value, signature)),
            _ => {
                let why =
                    text("/error").or_else(|| text("/message")).unwrap_or_else(|| format!("it answers with {code}"));
                Err(format!(
                    "mineskin.org cannot make a skin of this image: {}",
                    why.chars().take(200).collect::<String>()
                ))
            }
        };
    }
    Err("mineskin.org has too much to do. Try again in some minutes".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_addresses() {
        assert!(check("Notch").is_ok() && check(VIEWER).is_ok() && check("https://a.b/c.png?d=e").is_ok());
        assert!(
            check("two words").is_err()
                && check("https://a b").is_err()
                && check("ftp://a").is_err()
                && check("").is_err()
        );
        let f = |s: &str, slim: bool| file(Path::new("r"), s, slim);
        assert_eq!(f("Notch", false), f("notch", true));
        assert_ne!(f("http://a/B", false), f("http://a/b", false));
        assert_ne!(f("http://a/b", false), f("http://a/b", true));
    }

    #[test]
    fn a_kept_skin_needs_no_internet() {
        let root = std::env::temp_dir().join(format!("atomic-skins-{}", uuid::Uuid::new_v4()));
        let skin = Skin { from: "Notch".into(), value: "v".into(), signature: "s".into() };
        crate::disk::replace(&file(&root, "Notch", false), &serde_json::to_vec(&skin).unwrap()).unwrap();
        let (say, hear) = channel();
        find(&root, "notch", false, false, Box::new(move |found| say.send(found).unwrap()));
        assert_eq!(*hear.recv().unwrap().unwrap(), skin);
        std::fs::remove_dir_all(&root).unwrap();
        assert!(known(&root, "NOTCH", false).is_some());
    }
}
