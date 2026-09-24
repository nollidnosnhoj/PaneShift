//! Bounded session history and a nonblocking, owned file writer. No platform APIs.
use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, SyncSender, TrySendError},
    },
    thread::{self, JoinHandle},
};

pub(crate) const HISTORY_LIMIT: usize = 2_000;
const QUEUE_LIMIT: usize = 2_048;
const ENTRY_LIMIT: usize = 8 * 1_024;
const FILE_LIMIT: u64 = 2 * 1_024 * 1_024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Level {
    Info,
    Warn,
    Error,
    Debug,
}
#[derive(Clone, Copy, Debug)]
pub(crate) enum Category {
    Lifecycle,
    Command,
    Settings,
    Shortcut,
    Startup,
    Tray,
    Hook,
    Logging,
}

fn line(stamp: &str, level: Level, category: Category, message: &str) -> String {
    let mut result = format!("{stamp} [{level:?}] [{category:?}] ");
    // Messages come from explicit technical call sites, never arbitrary settings or titles.
    for c in message.chars() {
        match c {
            '\r' => result.push_str("\\r"),
            '\n' => result.push_str("\\n"),
            c if c.is_control() => result.extend(c.escape_default()),
            c => result.push(c),
        }
        if result.len() > ENTRY_LIMIT - 32 {
            result.push_str("… [truncated]");
            break;
        }
    }
    result
}

#[derive(Default)]
struct Feedback {
    failure: Option<String>,
    dropped: u64,
}

pub(crate) struct Logger {
    pub folder: Option<PathBuf>,
    pub diagnostic: bool,
    pub history: VecDeque<String>,
    pub evicted: u64,
    pub failure: Option<String>,
    pub dropped: u64,
    pending_dropped: Arc<AtomicU64>,
    sender: Option<SyncSender<String>>,
    worker: Option<JoinHandle<()>>,
    feedback: Arc<Mutex<Feedback>>,
    clock: fn() -> String,
}

impl Logger {
    pub fn new(
        folder: Option<PathBuf>,
        clock: fn() -> String,
        notify: Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        let worker_folder = folder.clone();
        Self::with_sink(folder, clock, notify, QUEUE_LIMIT, move || {
            RotatingFile::open(
                worker_folder.ok_or_else(|| {
                    io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA unavailable")
                })?,
                FILE_LIMIT,
            )
        })
    }

    fn with_sink<S: Sink + Send + 'static>(
        folder: Option<PathBuf>,
        clock: fn() -> String,
        notify: Arc<dyn Fn() + Send + Sync>,
        capacity: usize,
        open: impl FnOnce() -> io::Result<S> + Send + 'static,
    ) -> Self {
        let (sender, receiver) = mpsc::sync_channel::<String>(capacity);
        let pending_dropped = Arc::new(AtomicU64::new(0));
        let lost = pending_dropped.clone();
        let feedback = Arc::new(Mutex::new(Feedback::default()));
        let report = feedback.clone();
        let worker = thread::Builder::new().name("paneshift-log".into()).spawn(move || {
            let result = (|| {
                let mut sink = open()?;
                while let Ok(packet) = receiver.recv() {
                    let mut packet = Some(packet);
                    // Bound each batch so continuous producers cannot starve flushing.
                    for index in 0..QUEUE_LIMIT {
                        let Some(next) = packet.take() else { break };
                        if !next.is_empty() { sink.entry(&next)?; }
                        // Do not dequeue an entry after the last batch slot.
                        if index + 1 == QUEUE_LIMIT { break; }
                        packet = receiver.try_recv().ok();
                        if packet.is_none() { break; }
                    }
                    let count = lost.swap(0, Ordering::Relaxed);
                    if count != 0 {
                        sink.entry(&line(&clock(), Level::Warn, Category::Logging, &format!("File queue overflow: {count} entries lost")))?;
                        report.lock().unwrap().dropped += count;
                        notify();
                    }
                    sink.flush()?;
                }
                sink.flush()
            })();
            if let Err(e) = result {
                // Error strings from a sink may contain paths: keep only kind/code.
                report.lock().unwrap().failure = Some(format!("File logging unavailable ({:?}, OS code {:?}). Restart PaneShift to retry.", e.kind(), e.raw_os_error()));
                notify();
            }
        });
        let (sender, worker, failure) = match worker {
            Ok(worker) => (Some(sender), Some(worker), None),
            Err(e) => (
                None,
                None,
                Some(format!(
                    "File logging thread unavailable ({:?}). Restart PaneShift to retry.",
                    e.kind()
                )),
            ),
        };
        Self {
            folder,
            diagnostic: false,
            history: VecDeque::new(),
            evicted: 0,
            failure,
            dropped: 0,
            pending_dropped,
            sender,
            worker,
            feedback,
            clock,
        }
    }

    fn retain(&mut self, entry: String) {
        if self.history.len() == HISTORY_LIMIT {
            self.history.pop_front();
            self.evicted += 1;
        }
        self.history.push_back(entry);
    }

    pub fn record(&mut self, level: Level, category: Category, message: &str) {
        if level == Level::Debug && !self.diagnostic {
            return;
        }
        let stamp = (self.clock)();
        let entry = line(&stamp, level, category, message);
        self.retain(entry.clone());
        if self.failure.is_some() {
            return;
        }
        if let Some(sender) = &self.sender {
            match sender.try_send(entry) {
                Ok(()) => (),
                Err(TrySendError::Full(_)) => {
                    self.pending_dropped.fetch_add(1, Ordering::Relaxed);
                    self.dropped += 1;
                    // If the worker drained the queue between try_send and the
                    // counter increment, wake it to report the loss while idle.
                    let _ = sender.try_send(String::new());
                }
                Err(TrySendError::Disconnected(_)) => {
                    self.poll();
                }
            }
        }
    }

    pub fn poll(&mut self) {
        let (failure, dropped) = {
            let mut feedback = self.feedback.lock().unwrap();
            (
                feedback.failure.take(),
                std::mem::take(&mut feedback.dropped),
            )
        };
        if let Some(failure) = failure {
            self.retain(line(
                &(self.clock)(),
                Level::Warn,
                Category::Logging,
                &failure,
            ));
            self.failure = Some(failure);
            self.sender.take();
        }
        if dropped != 0 {
            self.retain(line(
                &(self.clock)(),
                Level::Warn,
                Category::Logging,
                &format!("File queue overflow: {dropped} entries lost"),
            ));
        }
    }

    pub fn text(&self) -> String {
        self.history.iter().map(|s| format!("{s}\r\n")).collect()
    }

    pub fn shutdown(&mut self) {
        self.sender.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        self.poll();
    }
}
impl Drop for Logger {
    fn drop(&mut self) {
        self.shutdown();
    }
}

trait Sink {
    fn entry(&mut self, entry: &str) -> io::Result<()>;
    fn flush(&mut self) -> io::Result<()>;
}

struct RotatingFile {
    folder: PathBuf,
    file: Option<File>,
    size: u64,
    limit: u64,
}
impl RotatingFile {
    fn open(folder: PathBuf, limit: u64) -> io::Result<Self> {
        fs::create_dir_all(&folder)?;
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(folder.join("paneshift.log"))?;
        let size = file.metadata()?.len();
        Ok(Self {
            folder,
            file: Some(file),
            size,
            limit,
        })
    }
    fn rotate(&mut self) -> io::Result<()> {
        self.flush()?;
        self.file.take();
        match fs::remove_file(self.folder.join("paneshift.4.log")) {
            Ok(()) => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(e) => return Err(e),
        }
        for index in (1..4).rev() {
            match fs::rename(
                self.folder.join(format!("paneshift.{index}.log")),
                self.folder.join(format!("paneshift.{}.log", index + 1)),
            ) {
                Ok(()) => (),
                Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                Err(e) => return Err(e),
            }
        }
        fs::rename(
            self.folder.join("paneshift.log"),
            self.folder.join("paneshift.1.log"),
        )?;
        self.file = Some(
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.folder.join("paneshift.log"))?,
        );
        self.size = 0;
        Ok(())
    }
}
impl Sink for RotatingFile {
    fn entry(&mut self, entry: &str) -> io::Result<()> {
        let bytes = entry.len() as u64 + 2;
        if self.size != 0 && self.size + bytes > self.limit {
            self.rotate()?;
        }
        let file = self.file.as_mut().unwrap();
        file.write_all(entry.as_bytes())?;
        file.write_all(b"\r\n")?;
        self.size += bytes;
        Ok(())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.as_mut().unwrap().flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn clock() -> String {
        "2026-09-23T12:34:56.789-10:00".into()
    }
    fn silent() -> Arc<dyn Fn() + Send + Sync> {
        Arc::new(|| {})
    }
    #[derive(Clone, Default)]
    struct Memory(Arc<Mutex<Vec<String>>>);
    impl Sink for Memory {
        fn entry(&mut self, entry: &str) -> io::Result<()> {
            self.0.lock().unwrap().push(entry.into());
            Ok(())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path =
                std::env::temp_dir().join(format!("paneshift-logs-{}-{stamp}", std::process::id()));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn formatting_is_single_line_and_utf8_bounded() {
        let entry = line(&clock(), Level::Warn, Category::Command, "a\r\nb\0\t雪");
        assert_eq!(
            entry,
            "2026-09-23T12:34:56.789-10:00 [Warn] [Command] a\\r\\nb\\u{0}\\t雪"
        );
        let entry = line(
            &clock(),
            Level::Info,
            Category::Logging,
            &"雪".repeat(ENTRY_LIMIT),
        );
        assert!(entry.len() <= ENTRY_LIMIT);
        assert!(entry.ends_with("[truncated]"));
    }

    #[test]
    fn session_history_is_bounded_and_diagnostics_are_opt_in() {
        let memory = Memory::default();
        let sink = memory.clone();
        let mut logger = Logger::with_sink(None, clock, silent(), 4096, || Ok(sink));
        logger.record(Level::Debug, Category::Command, "disabled detail");
        assert!(logger.history.is_empty());
        logger.diagnostic = true;
        logger.record(Level::Debug, Category::Command, "enabled detail");
        for index in 0..HISTORY_LIMIT {
            logger.record(Level::Info, Category::Command, &format!("event {index}"));
        }
        assert_eq!(logger.evicted, 1);
        assert_eq!(logger.history.len(), HISTORY_LIMIT);
        assert!(logger.history.front().unwrap().ends_with("event 0"));
        logger.shutdown();
        let entries = memory.0.lock().unwrap();
        assert_eq!(entries.len(), HISTORY_LIMIT + 1);
        assert!(entries[0].contains("[Debug]"));
        assert!(entries.last().unwrap().ends_with("event 1999"));
    }

    #[test]
    fn rotation_bounds_disk_and_appends_across_sessions() {
        let temp = Temp::new();
        {
            let mut file = RotatingFile::open(temp.0.clone(), 12).unwrap();
            file.entry("aaaa").unwrap();
            file.entry("bbbb").unwrap();
        }
        {
            let mut file = RotatingFile::open(temp.0.clone(), 12).unwrap();
            for n in 0..12 {
                file.entry(&format!("{n:04}")).unwrap();
            }
        }
        assert_eq!(
            fs::read_to_string(temp.0.join("paneshift.log")).unwrap(),
            "0010\r\n0011\r\n"
        );
        assert_eq!(
            fs::read_to_string(temp.0.join("paneshift.4.log")).unwrap(),
            "0002\r\n0003\r\n"
        );
        assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 5);
        for item in fs::read_dir(&temp.0).unwrap() {
            assert_eq!(item.unwrap().metadata().unwrap().len(), 12);
        }
    }

    #[test]
    fn overflow_is_reported_without_a_later_event_and_shutdown_drains() {
        let (release, blocked) = mpsc::channel();
        let (notify, notified) = mpsc::channel();
        let memory = Memory::default();
        let sink = memory.clone();
        let mut logger = Logger::with_sink(
            None,
            clock,
            Arc::new(move || {
                let _ = notify.send(());
            }),
            2,
            move || {
                blocked.recv().unwrap();
                Ok(sink)
            },
        );
        for index in 0..5 {
            logger.record(Level::Info, Category::Command, &format!("event {index}"));
        }
        assert_eq!(logger.dropped, 3);
        release.send(()).unwrap();
        notified
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        logger.poll();
        assert!(logger.text().contains("3 entries lost"));
        logger.shutdown();
        let entries = memory.0.lock().unwrap();
        assert_eq!(entries.len(), 3);
        assert!(entries[0].ends_with("event 0"));
        assert!(entries[1].ends_with("event 1"));
        assert!(entries[2].contains("3 entries lost"));
    }

    #[test]
    fn open_and_write_failures_preserve_memory_and_hide_private_error_text() {
        struct Broken;
        impl Sink for Broken {
            fn entry(&mut self, _: &str) -> io::Result<()> {
                Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "C:\\secret\\document.txt",
                ))
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        for fail_open in [true, false] {
            let mut logger = Logger::with_sink(None, clock, silent(), 8, move || {
                if fail_open {
                    Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        "private title",
                    ))
                } else {
                    Ok(Broken)
                }
            });
            logger.record(Level::Info, Category::Command, "first event");
            logger.shutdown();
            assert!(
                logger
                    .failure
                    .as_ref()
                    .unwrap()
                    .contains("PermissionDenied")
            );
            logger.record(Level::Info, Category::Command, "still working");
            assert!(logger.text().contains("first event"));
            assert!(logger.text().contains("still working"));
            assert!(!logger.text().contains("secret"));
            assert!(!logger.text().contains("private title"));
            assert!(!logger.text().contains("document.txt"));
        }
    }

    #[test]
    fn rotation_failure_disables_file_without_panicking() {
        let temp = Temp::new();
        fs::create_dir(temp.0.join("paneshift.4.log")).unwrap();
        let folder = temp.0.clone();
        let mut logger = Logger::with_sink(Some(folder.clone()), clock, silent(), 8, move || {
            RotatingFile::open(folder, 100)
        });
        for _ in 0..5 {
            logger.record(Level::Info, Category::Lifecycle, "rotation test");
        }
        logger.shutdown();
        assert!(logger.failure.is_some());
        assert_eq!(
            logger
                .history
                .iter()
                .filter(|s| s.contains("rotation test"))
                .count(),
            5
        );
    }
}
