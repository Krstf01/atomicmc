//! Writes small files of the Network away from the tick, in the order they were handed over.

use parking_lot::Mutex;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

thread_local! {
    static WAITED: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

/// Do something that waits for the disk. A plugin that asked for it does not have to answer for that time.
pub fn waiting<T>(work: impl FnOnce() -> T) -> T {
    let (before, begun) = (waited(), Instant::now());
    let result = work();
    // What waited in there is part of it.
    WAITED.set(before + begun.elapsed());
    result
}

/// How long this thread was [`waiting`] so far.
pub fn waited() -> Duration {
    WAITED.get()
}

/// Contents of files that are not on the disk yet.
type Latest = Mutex<BTreeMap<PathBuf, Arc<[u8]>>>;

enum Job {
    Replace(PathBuf, Vec<u8>),
    /// Write what [`Latest`] has for this file, unless that has happened already.
    Latest(PathBuf),
    Append(PathBuf, Vec<u8>),
    Settle(Sender<()>),
}

pub struct Disk {
    jobs: Option<Sender<Job>>,
    thread: Option<JoinHandle<()>>,
    latest: Arc<Latest>,
}

impl Disk {
    pub fn start() -> io::Result<Self> {
        let (jobs, work) = channel();
        let latest = Arc::new(Latest::default());
        let theirs = latest.clone();
        let thread = std::thread::Builder::new().name("atomic-disk".into()).spawn(move || run(&work, &theirs))?;
        Ok(Self { jobs: Some(jobs), thread: Some(thread), latest })
    }

    fn hand_over(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(job);
        }
    }

    /// Put a file in place of the old one. Whoever reads it sees either of them, never half of one.
    pub fn replace(&self, path: &Path, contents: Vec<u8>) {
        self.hand_over(Job::Replace(path.into(), contents));
    }

    /// Like [`Self::replace`], for a file that may change many times in a row: only the latest contents are written.
    /// Until they are, [`Self::is_behind`] says that the file is an old one.
    pub fn replace_latest(&self, path: &Path, contents: Vec<u8>) {
        self.latest.lock().insert(path.into(), contents.into());
        self.hand_over(Job::Latest(path.into()));
    }

    /// Whether newer contents of this file are still on their way to the disk.
    pub fn is_behind(&self, path: &Path) -> bool {
        self.latest.lock().contains_key(path)
    }

    /// Returns once no file is [behind](Self::is_behind). For whoever is about to read, move or delete them.
    pub fn catch_up(&self) {
        if !self.latest.lock().is_empty() {
            waiting(|| self.settle());
        }
    }

    pub fn append(&self, path: &Path, contents: Vec<u8>) {
        self.hand_over(Job::Append(path.into(), contents));
    }

    /// Returns once everything handed over so far is on the disk.
    pub fn settle(&self) {
        let (done, wait) = channel();
        self.hand_over(Job::Settle(done));
        let _ = wait.recv();
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        self.jobs = None;
        let _ = self.thread.take().map(JoinHandle::join);
    }
}

pub fn replace(path: &Path, contents: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let mut file = File::create(&temp)?;
    file.write_all(contents)?;
    file.sync_all()?;
    drop(file);
    fs::rename(temp, path)
}

fn append(path: &Path, contents: &[u8]) -> io::Result<File> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(contents)?;
    Ok(file)
}

/// Windows refuses while somebody else, such as a virus scanner, looks at the file.
fn replace_patiently(path: &Path, contents: &[u8]) -> io::Result<()> {
    for _ in 0..5 {
        if replace(path, contents).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    replace(path, contents)
}

fn run(work: &Receiver<Job>, latest: &Latest) {
    // Appended to but not yet told to reach the disk itself.
    let mut loose: Option<(PathBuf, File)> = None;
    let sync = |loose: &mut Option<(PathBuf, File)>| {
        if let Some((path, file)) = loose.take() {
            if let Err(error) = file.sync_data() {
                tracing::error!("Could not write {}: {error}", path.display());
            }
        }
    };
    loop {
        let job = match loose {
            Some(_) => match work.recv_timeout(Duration::from_millis(200)) {
                Ok(job) => job,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    sync(&mut loose);
                    continue;
                }
                Err(_) => break,
            },
            None => match work.recv() {
                Ok(job) => job,
                Err(_) => break,
            },
        };
        let (path, result) = match job {
            Job::Replace(path, contents) => {
                sync(&mut loose);
                let result = replace(&path, &contents);
                (path, result)
            }
            Job::Latest(path) => {
                let Some(contents) = latest.lock().get(&path).cloned() else { continue };
                sync(&mut loose);
                let result = replace_patiently(&path, &contents);
                let mut latest = latest.lock();
                // Something newer has a job of its own.
                if latest.get(&path).is_some_and(|now| Arc::ptr_eq(now, &contents)) {
                    latest.remove(&path);
                }
                (path, result)
            }
            Job::Append(path, contents) => match append(&path, &contents) {
                Ok(file) => {
                    if loose.as_ref().is_some_and(|l| l.0 != path) {
                        sync(&mut loose);
                    }
                    loose = Some((path, file));
                    continue;
                }
                Err(error) => (path, Err(error)),
            },
            Job::Settle(done) => {
                sync(&mut loose);
                let _ = done.send(());
                continue;
            }
        };
        if let Err(error) = result {
            tracing::error!("Could not write {}: {error}", path.display());
        }
    }
    sync(&mut loose);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_contents_win_and_keep_their_place_in_the_order() {
        let folder = std::env::temp_dir().join(format!("atomic-disk-{}", std::process::id()));
        let (file, log) = (folder.join("a/npcs.toml"), folder.join("log"));
        let disk = Disk::start().unwrap();
        disk.catch_up();
        for n in 0..500 {
            disk.replace_latest(&file, format!("{n}").into_bytes());
            disk.append(&log, format!("{n}\n").into_bytes());
        }
        disk.catch_up();
        assert!(!disk.is_behind(&file));
        assert_eq!(fs::read_to_string(&file).unwrap(), "499");
        // Whatever was handed over before is there as well.
        assert_eq!(fs::read_to_string(&log).unwrap().lines().count(), 500);

        // What waits when the server stops is written.
        disk.replace_latest(&file, b"last".to_vec());
        drop(disk);
        assert_eq!(fs::read_to_string(&file).unwrap(), "last");

        // A file that cannot be written does not count as on its way for ever.
        let disk = Disk::start().unwrap();
        disk.replace_latest(&log.join("npcs.toml"), Vec::new());
        assert!(disk.is_behind(&log.join("npcs.toml")));
        disk.catch_up();
        assert!(!disk.is_behind(&log.join("npcs.toml")));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn waiting_inside_of_waiting_counts_once() {
        let nap = || std::thread::sleep(Duration::from_millis(20));
        let before = waited();
        nap();
        assert_eq!(waited(), before);
        let begun = Instant::now();
        waiting(|| {
            waiting(nap);
            nap();
        });
        let counted = waited() - before;
        assert!(counted >= Duration::from_millis(40) && counted <= begun.elapsed(), "{counted:?}");
    }
}
