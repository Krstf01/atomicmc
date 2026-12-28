//! Writes small files of the Network away from the tick, in the order they were handed over.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

enum Job {
    Replace(PathBuf, Vec<u8>),
    Append(PathBuf, Vec<u8>),
    Settle(Sender<()>),
}

pub struct Disk {
    jobs: Option<Sender<Job>>,
    thread: Option<JoinHandle<()>>,
}

impl Disk {
    pub fn start() -> io::Result<Self> {
        let (jobs, work) = channel();
        let thread = std::thread::Builder::new().name("atomic-disk".into()).spawn(move || run(&work))?;
        Ok(Self { jobs: Some(jobs), thread: Some(thread) })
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

fn run(work: &Receiver<Job>) {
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
