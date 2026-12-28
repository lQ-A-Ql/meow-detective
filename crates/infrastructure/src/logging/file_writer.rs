use super::{session::LogSession, LogConfig, LogError, LogRecord};
use crossbeam_channel::{Receiver, Sender};
use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Debug, Clone, Default)]
pub struct WriterHealth {
    pub failure: Option<String>,
    pub dropped: [u64; 3],
    pub failed_records: u64,
    pub queued_records: usize,
    pub queued_bytes: usize,
    pub written_sequence: u64,
}

struct FileRecord {
    record: Arc<LogRecord>,
    json: String,
}

enum Control {
    Flush(Sender<Result<(), String>>),
    Reopen(Sender<Result<(), String>>),
    Shutdown(Sender<Result<(), String>>),
}

pub(crate) struct FileQueue {
    records: Sender<FileRecord>,
    control: Sender<Control>,
    pub health: Arc<Mutex<WriterHealth>>,
    capacity: usize,
    budget: usize,
}

impl FileQueue {
    pub fn start(session: LogSession, config: &LogConfig) -> Result<Self, LogError> {
        let writer = DiskWriter::open(
            session.directory.clone(),
            config.file_bytes,
            config.archives,
        )?;
        let (records, input) = crossbeam_channel::bounded(config.queue_records);
        let (control, commands) = crossbeam_channel::bounded(8);
        let health = Arc::new(Mutex::new(WriterHealth::default()));
        let worker_health = health.clone();
        std::thread::Builder::new()
            .name("application-log-writer".into())
            .spawn(move || {
                let _lease = session.lease;
                run_worker(writer, input, commands, worker_health);
            })?;
        Ok(Self {
            records,
            control,
            health,
            capacity: config.queue_records,
            budget: config.queue_bytes,
        })
    }

    pub fn enqueue(&self, record: Arc<LogRecord>, json: String) {
        let index = record.level.index();
        let watermark = [75, 90, 100][index];
        let mut health = self.health.lock().expect("log writer health");
        let bytes = json.len() * 2;
        if health.queued_records + 1 > self.capacity * watermark / 100
            || health.queued_bytes + bytes > self.budget * watermark / 100
        {
            health.dropped[index] += 1;
            return;
        }
        health.queued_records += 1;
        health.queued_bytes += bytes;
        if self.records.try_send(FileRecord { record, json }).is_err() {
            health.queued_records -= 1;
            health.queued_bytes -= bytes;
            health.dropped[index] += 1;
        }
    }

    pub fn flush(&self) -> Result<(), LogError> {
        self.request(Control::Flush)
    }

    pub fn reopen(&self) -> Result<(), LogError> {
        self.request(Control::Reopen)
    }

    pub fn shutdown(&self) -> Result<(), LogError> {
        self.request(Control::Shutdown)
    }

    fn request(
        &self,
        make: impl FnOnce(Sender<Result<(), String>>) -> Control,
    ) -> Result<(), LogError> {
        let (reply, response) = crossbeam_channel::bounded(1);
        self.control
            .send_timeout(make(reply), Duration::from_millis(200))
            .map_err(|_| LogError::WriterUnavailable)?;
        response
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| LogError::FlushTimeout)?
            .map_err(LogError::Writer)
    }
}

fn run_worker(
    mut writer: DiskWriter,
    input: Receiver<FileRecord>,
    control: Receiver<Control>,
    health: Arc<Mutex<WriterHealth>>,
) {
    loop {
        crossbeam_channel::select_biased! {
            recv(control) -> command => {
                let Ok(command) = command else { break };
                let shutdown = matches!(command, Control::Shutdown(_));
                for _ in 0..input.len() {
                    if let Ok(record) = input.try_recv() {
                        write_one(&mut writer, record, &health);
                    }
                }
                let (reply, result) = match command {
                    Control::Reopen(reply) => (reply, writer.reopen()),
                    Control::Flush(reply) | Control::Shutdown(reply) => (reply, writer.flush()),
                };
                health.lock().expect("log writer health").failure = result.as_ref().err().cloned();
                let _ = reply.send(result);
                if shutdown { break; }
            }
            recv(input) -> record => {
                let Ok(record) = record else { break };
                write_one(&mut writer, record, &health);
            }
            default(Duration::from_secs(1)) => {
                if let Err(error) = writer.flush() {
                    health.lock().expect("log writer health").failure = Some(error);
                }
            }
        }
    }
}

fn write_one(writer: &mut DiskWriter, input: FileRecord, health: &Mutex<WriterHealth>) {
    {
        let mut health = health.lock().expect("log writer health");
        health.queued_records -= 1;
        health.queued_bytes -= input.json.len() * 2;
    }
    let result = writer.write(&input);
    let mut health = health.lock().expect("log writer health");
    match result {
        Ok(()) => health.written_sequence = input.record.sequence,
        Err(error) => {
            health.failure = Some(error);
            health.failed_records += 1;
        }
    }
}

struct DiskWriter {
    file: Option<File>,
    directory: PathBuf,
    size: u64,
    limit: u64,
    archives: usize,
    next_archive: u64,
    failure: Option<String>,
}

const CURRENT_LOG_FILE: &str = "runtime_rCURRENT.jsonl";

impl DiskWriter {
    fn open(directory: PathBuf, limit: u64, archives: usize) -> Result<Self, LogError> {
        let (file, size) = open_current_file(&directory)?;
        let next_archive = existing_archives(&directory)?
            .into_iter()
            .map(|(index, _)| index.saturating_add(1))
            .max()
            .unwrap_or(0);
        Ok(Self {
            file: Some(file),
            directory,
            size,
            limit,
            archives,
            next_archive,
            failure: None,
        })
    }

    fn write(&mut self, input: &FileRecord) -> Result<(), String> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        let result = self
            .write_record(input)
            .map_err(|error| super::fields::sanitize(&error.to_string()));
        if let Err(error) = &result {
            self.failure = Some(error.clone());
        }
        result
    }

    fn write_record(&mut self, input: &FileRecord) -> io::Result<()> {
        let bytes = input.json.len() as u64 + 1;
        if self.size.saturating_add(bytes) > self.limit {
            self.rotate()?;
        }
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| io::Error::other("log file is closed"))?;
        file.write_all(input.json.as_bytes())?;
        file.write_all(b"\n")?;
        self.size = self.size.saturating_add(bytes);
        if input.record.level == super::LogLevel::Error {
            file.flush()?;
        }
        Ok(())
    }

    fn rotate(&mut self) -> io::Result<()> {
        // Release our own handle first so Windows allows renaming the active file,
        // while external holders without DELETE sharing still trigger a rotation error.
        if let Some(mut file) = self.file.take() {
            file.flush()?;
            drop(file);
        }
        let current = self.directory.join(CURRENT_LOG_FILE);
        if self.archives == 0 {
            if let Err(error) = std::fs::remove_file(&current) {
                if error.kind() != io::ErrorKind::NotFound {
                    return Err(error);
                }
            }
        } else {
            let archive = self
                .directory
                .join(format!("runtime_r{:05}.jsonl", self.next_archive));
            std::fs::rename(&current, &archive)?;
            self.next_archive = self.next_archive.saturating_add(1);
            prune_archives(&self.directory, self.archives)?;
        }
        let (file, size) = open_current_file(&self.directory)?;
        self.file = Some(file);
        self.size = size;
        Ok(())
    }

    fn flush(&mut self) -> Result<(), String> {
        if let Some(error) = &self.failure {
            return Err(error.clone());
        }
        let result = match self.file.as_mut() {
            Some(file) => file
                .flush()
                .map_err(|error| super::fields::sanitize(&error.to_string())),
            None => Err("log file is closed".to_owned()),
        };
        if let Err(error) = &result {
            self.failure = Some(error.clone());
        }
        result
    }

    fn reopen(&mut self) -> Result<(), String> {
        drop(self.file.take());
        *self = Self::open(self.directory.clone(), self.limit, self.archives)
            .map_err(|error| super::fields::sanitize(&error.to_string()))?;
        Ok(())
    }
}

fn open_current_file(directory: &Path) -> io::Result<(File, u64)> {
    let current = directory.join(CURRENT_LOG_FILE);
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&current)?;
    let size = file.metadata()?.len();
    Ok((file, size))
}

fn archive_index(name: &str) -> Option<u64> {
    let digits = name.strip_prefix("runtime_r")?.strip_suffix(".jsonl")?;
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse::<u64>().ok()
}

fn existing_archives(directory: &Path) -> io::Result<Vec<(u64, PathBuf)>> {
    let mut archives = Vec::new();
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        if let Some(index) = name.to_str().and_then(archive_index) {
            archives.push((index, entry.path()));
        }
    }
    archives.sort_by_key(|(index, _)| *index);
    Ok(archives)
}

fn prune_archives(directory: &Path, keep: usize) -> io::Result<()> {
    let archives = existing_archives(directory)?;
    if archives.len() <= keep {
        return Ok(());
    }
    let remove_count = archives.len() - keep;
    for (_, path) in archives.into_iter().take(remove_count) {
        if let Err(error) = std::fs::remove_file(path) {
            if error.kind() != io::ErrorKind::NotFound {
                return Err(error);
            }
        }
    }
    Ok(())
}
