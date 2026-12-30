// SPDX-License-Identifier: MIT OR Apache-2.0
//! Bounded background transfer manager and cancellable, generation-tagged
//! asynchronous file search for `dl-files`.
//!
//! Keeps blocking copy/move/archive/mount/search work strictly off the UI thread
//! with explicit cancellation (`Arc<AtomicBool>`), bounded worker concurrency,
//! retry metadata, and bounded history.

use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;

use crate::archive::{
    compress_to_archive, extract_archive, BackendCapabilities, CompressOptions, ExtractOptions,
};
use crate::fs_ops::{copy_to_dir, count_tree_bytes, move_to_dir, ConflictPolicy, UndoAction};
use crate::model::{classify_entry, system_time_epoch_s, DirEntryItem, EntryKind};
use crate::mounts::{mount_disk_image, unmount_volume, ManagedMount, MountedVolume};

const MAX_ACTIVE_JOBS: usize = 2;
const MAX_HISTORY: usize = 24;
const MAX_SEARCH_RESULTS: usize = 500;
const MAX_SEARCH_DEPTH: usize = 4;

#[derive(Clone, Debug)]
pub enum TransferSpec {
    Copy {
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        policy: ConflictPolicy,
    },
    Move {
        sources: Vec<PathBuf>,
        dest_dir: PathBuf,
        policy: ConflictPolicy,
    },
    Extract {
        archive: PathBuf,
        options: ExtractOptions,
    },
    Compress {
        sources: Vec<PathBuf>,
        options: CompressOptions,
    },
    MountImage {
        image_path: PathBuf,
        existing_managed: Vec<ManagedMount>,
    },
    UnmountVolume {
        volume: MountedVolume,
        active_dir: Option<PathBuf>,
        existing_managed: Vec<ManagedMount>,
    },
}

impl TransferSpec {
    pub fn title(&self) -> String {
        match self {
            Self::Copy { sources, .. } => format!("Copy {} item(s)", sources.len()),
            Self::Move { sources, .. } => format!("Move {} item(s)", sources.len()),
            Self::Extract { archive, .. } => format!(
                "Extract {}",
                archive.file_name().unwrap_or_default().to_string_lossy()
            ),
            Self::Compress { options, .. } => format!(
                "Compress {}",
                options
                    .output_path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
            ),
            Self::MountImage { image_path, .. } => format!(
                "Mount {}",
                image_path.file_name().unwrap_or_default().to_string_lossy()
            ),
            Self::UnmountVolume { volume, .. } => format!(
                "Eject {}",
                volume
                    .mount_point
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobStatus {
    Queued,
    Running,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Clone, Debug)]
pub struct TransferRecord {
    pub id: u64,
    pub title: String,
    pub detail: String,
    pub progress_pct: u8,
    pub status: JobStatus,
    pub spec: TransferSpec,
    pub error: Option<String>,
}

pub enum JobUpdate {
    Progress {
        id: u64,
        pct: u8,
        detail: String,
    },
    Finished {
        id: u64,
        outcome: Result<JobPayload, String>,
        cancelled: bool,
    },
}

pub enum JobPayload {
    Summary(String, Vec<UndoAction>),
    Mounted(MountedVolume),
    Unmounted(MountedVolume),
}

pub struct DrainReport {
    pub reload_needed: bool,
    pub new_mount: Option<MountedVolume>,
    pub removed_mount: Option<MountedVolume>,
    pub undo_actions: Vec<UndoAction>,
    pub message: Option<String>,
}

pub struct TransferManager {
    next_id: u64,
    tx: Sender<JobUpdate>,
    rx: Receiver<JobUpdate>,
    caps: BackendCapabilities,
    active_cancels: Vec<(u64, Arc<AtomicBool>)>,
    queued: VecDeque<(u64, TransferSpec)>,
    pub records: Vec<TransferRecord>,
}

impl TransferManager {
    pub fn new(caps: BackendCapabilities) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            next_id: 1,
            tx,
            rx,
            caps,
            active_cancels: Vec::new(),
            queued: VecDeque::new(),
            records: Vec::new(),
        }
    }

    pub fn enqueue(&mut self, spec: TransferSpec) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let rec = TransferRecord {
            id,
            title: spec.title(),
            detail: "Queued".into(),
            progress_pct: 0,
            status: JobStatus::Queued,
            spec: spec.clone(),
            error: None,
        };
        self.records.insert(0, rec);
        self.records.truncate(MAX_HISTORY);
        self.queued.push_back((id, spec));
        self.pump_queue();
        id
    }

    pub fn cancel(&mut self, id: u64) -> bool {
        if let Some((_, flag)) = self.active_cancels.iter().find(|(jid, _)| *jid == id) {
            flag.store(true, Ordering::Release);
            return true;
        }
        if let Some(pos) = self.queued.iter().position(|(jid, _)| *jid == id) {
            self.queued.remove(pos);
            if let Some(rec) = self.records.iter_mut().find(|r| r.id == id) {
                rec.status = JobStatus::Cancelled;
                rec.detail = "Cancelled".into();
            }
            return true;
        }
        false
    }

    pub fn retry(&mut self, id: u64) -> Option<u64> {
        let spec = self
            .records
            .iter()
            .find(|r| r.id == id && matches!(r.status, JobStatus::Failed | JobStatus::Cancelled))
            .map(|r| r.spec.clone())?;
        Some(self.enqueue(spec))
    }

    pub fn active_count(&self) -> usize {
        self.active_cancels.len() + self.queued.len()
    }

    fn pump_queue(&mut self) {
        while self.active_cancels.len() < MAX_ACTIVE_JOBS {
            let Some((id, spec)) = self.queued.pop_front() else {
                break;
            };
            let cancel = Arc::new(AtomicBool::new(false));
            self.active_cancels.push((id, Arc::clone(&cancel)));
            if let Some(rec) = self.records.iter_mut().find(|r| r.id == id) {
                rec.status = JobStatus::Running;
                rec.detail = "Starting...".into();
            }
            let tx = self.tx.clone();
            let caps = self.caps.clone();
            thread::spawn(move || {
                let outcome = run_job(id, spec, &caps, &cancel, &tx);
                let was_cancelled = cancel.load(Ordering::Acquire);
                let _ = tx.send(JobUpdate::Finished {
                    id,
                    outcome,
                    cancelled: was_cancelled,
                });
            });
        }
    }

    pub fn drain(&mut self) -> DrainReport {
        let mut report = DrainReport {
            reload_needed: false,
            new_mount: None,
            removed_mount: None,
            undo_actions: Vec::new(),
            message: None,
        };
        while let Ok(upd) = self.rx.try_recv() {
            match upd {
                JobUpdate::Progress { id, pct, detail } => {
                    if let Some(rec) = self.records.iter_mut().find(|r| r.id == id) {
                        rec.progress_pct = pct.min(100);
                        rec.detail = detail;
                    }
                }
                JobUpdate::Finished {
                    id,
                    outcome,
                    cancelled,
                } => {
                    self.active_cancels.retain(|(jid, _)| *jid != id);
                    // Clear any temporary password immediately once operation completes.
                    if let Some(rec) = self.records.iter_mut().find(|r| r.id == id) {
                        match &mut rec.spec {
                            TransferSpec::Extract { options, .. } => {
                                options.password = None;
                            }
                            TransferSpec::Compress { options, .. } => {
                                options.password = None;
                            }
                            _ => {}
                        }
                    }
                    match outcome {
                        Ok(JobPayload::Summary(msg, undos)) => {
                            if let Some(rec) = self.records.iter_mut().find(|r| r.id == id) {
                                rec.status = JobStatus::Completed;
                                rec.progress_pct = 100;
                                rec.detail = msg.clone();
                            }
                            report.reload_needed = true;
                            report.undo_actions.extend(undos);
                            report.message = Some(msg);
                        }
                        Ok(JobPayload::Mounted(vol)) => {
                            let msg = format!("Mounted at {}", vol.mount_point.display());
                            if let Some(rec) = self.records.iter_mut().find(|r| r.id == id) {
                                rec.status = JobStatus::Completed;
                                rec.progress_pct = 100;
                                rec.detail = msg.clone();
                            }
                            report.reload_needed = true;
                            report.new_mount = Some(vol);
                            report.message = Some(msg);
                        }
                        Ok(JobPayload::Unmounted(vol)) => {
                            let msg = format!("Ejected {}", vol.mount_point.display());
                            if let Some(rec) = self.records.iter_mut().find(|r| r.id == id) {
                                rec.status = JobStatus::Completed;
                                rec.progress_pct = 100;
                                rec.detail = msg.clone();
                            }
                            report.reload_needed = true;
                            report.removed_mount = Some(vol);
                            report.message = Some(msg);
                        }
                        Err(err) => {
                            let st = if cancelled || err.to_ascii_lowercase().contains("cancel") {
                                JobStatus::Cancelled
                            } else {
                                JobStatus::Failed
                            };
                            if let Some(rec) = self.records.iter_mut().find(|r| r.id == id) {
                                rec.status = st;
                                rec.detail = err.clone();
                                rec.error = Some(err.clone());
                            }
                            report.reload_needed = true;
                            report.message = Some(err);
                        }
                    }
                }
            }
        }
        self.pump_queue();
        report
    }
}

fn run_job(
    id: u64,
    spec: TransferSpec,
    caps: &BackendCapabilities,
    cancel: &AtomicBool,
    tx: &Sender<JobUpdate>,
) -> Result<JobPayload, String> {
    match spec {
        TransferSpec::Copy {
            sources,
            dest_dir,
            policy,
        } => {
            let total_bytes: u64 = sources
                .iter()
                .map(|p| count_tree_bytes(p))
                .fold(0u64, u64::saturating_add)
                .max(1);
            let mut done = 0u64;
            let mut copied = 0usize;
            for src in &sources {
                let mut progress = |bytes: u64, name: &str| {
                    let pct = ((bytes.saturating_mul(100)) / total_bytes).min(99) as u8;
                    let _ = tx.send(JobUpdate::Progress {
                        id,
                        pct,
                        detail: name.to_owned(),
                    });
                };
                if copy_to_dir(src, &dest_dir, policy, cancel, &mut done, &mut progress)?.is_some()
                {
                    copied += 1;
                }
            }
            Ok(JobPayload::Summary(
                format!("Copied {copied} item(s)"),
                Vec::new(),
            ))
        }
        TransferSpec::Move {
            sources,
            dest_dir,
            policy,
        } => {
            let total_bytes: u64 = sources
                .iter()
                .map(|p| count_tree_bytes(p))
                .fold(0u64, u64::saturating_add)
                .max(1);
            let mut done = 0u64;
            let mut undos = Vec::new();
            for src in &sources {
                let mut progress = |bytes: u64, name: &str| {
                    let pct = ((bytes.saturating_mul(100)) / total_bytes).min(99) as u8;
                    let _ = tx.send(JobUpdate::Progress {
                        id,
                        pct,
                        detail: name.to_owned(),
                    });
                };
                if let Some((_, u)) =
                    move_to_dir(src, &dest_dir, policy, cancel, &mut done, &mut progress)?
                {
                    undos.push(u);
                }
            }
            Ok(JobPayload::Summary(
                format!("Moved {} item(s)", undos.len()),
                undos,
            ))
        }
        TransferSpec::Extract { archive, options } => {
            let mut progress = |done: usize, total: usize, name: &str| {
                let pct = (done * 100).checked_div(total).map_or(50, |v| v.min(99)) as u8;
                let _ = tx.send(JobUpdate::Progress {
                    id,
                    pct,
                    detail: name.to_owned(),
                });
            };
            let n = extract_archive(&archive, &options, caps, cancel, &mut progress)?;
            Ok(JobPayload::Summary(
                format!("Extracted {n} item(s)"),
                Vec::new(),
            ))
        }
        TransferSpec::Compress { sources, options } => {
            let mut progress = |done: usize, total: usize, name: &str| {
                let pct = (done * 100).checked_div(total).map_or(50, |v| v.min(99)) as u8;
                let _ = tx.send(JobUpdate::Progress {
                    id,
                    pct,
                    detail: name.to_owned(),
                });
            };
            let n = compress_to_archive(&sources, &options, caps, cancel, &mut progress)?;
            Ok(JobPayload::Summary(
                format!(
                    "Created {} ({n} item(s))",
                    options
                        .output_path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                ),
                Vec::new(),
            ))
        }
        TransferSpec::MountImage {
            image_path,
            mut existing_managed,
        } => {
            let vol = mount_disk_image(&image_path, &mut existing_managed)?;
            Ok(JobPayload::Mounted(vol))
        }
        TransferSpec::UnmountVolume {
            volume,
            active_dir,
            mut existing_managed,
        } => {
            unmount_volume(&volume, active_dir.as_deref(), &mut existing_managed)?;
            Ok(JobPayload::Unmounted(volume))
        }
    }
}

/// Generation-tagged, bounded, cancellable async file search coordinator.
#[derive(Default)]
pub struct SearchCoordinator {
    pub generation: u64,
    pub running: bool,
    pub filter_kind: Option<EntryKind>,
    pub recursive: bool,
    cancel: Option<Arc<AtomicBool>>,
    rx: Option<Receiver<(u64, Vec<DirEntryItem>)>>,
}

impl SearchCoordinator {
    pub fn cancel_active(&mut self) {
        if let Some(flag) = self.cancel.take() {
            flag.store(true, Ordering::Release);
        }
        self.rx = None;
        self.running = false;
    }

    pub fn start(
        &mut self,
        root: PathBuf,
        query: String,
        show_hidden: bool,
        recursive: bool,
        filter_kind: Option<EntryKind>,
    ) {
        self.cancel_active();
        let trimmed = query.trim().to_ascii_lowercase();
        if trimmed.is_empty() && filter_kind.is_none() {
            return;
        }
        self.generation += 1;
        let gen = self.generation;
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = Arc::clone(&cancel);
        let (tx, rx) = mpsc::channel();
        self.cancel = Some(cancel);
        self.rx = Some(rx);
        self.running = true;

        thread::spawn(move || {
            let mut results = Vec::new();
            let mut stack = vec![(root, 0usize)];
            while let Some((dir, depth)) = stack.pop() {
                if cancel_bg.load(Ordering::Acquire) || results.len() >= MAX_SEARCH_RESULTS {
                    break;
                }
                let Ok(rd) = fs::read_dir(&dir) else {
                    continue;
                };
                for entry in rd.flatten() {
                    if cancel_bg.load(Ordering::Acquire) || results.len() >= MAX_SEARCH_RESULTS {
                        break;
                    }
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if !show_hidden && name.starts_with('.') {
                        continue;
                    }
                    let path = entry.path();
                    let Ok(meta) = fs::symlink_metadata(&path) else {
                        continue;
                    };
                    let is_symlink = meta.file_type().is_symlink();
                    let is_dir = meta.is_dir() && !is_symlink;
                    let kind = classify_entry(&path, is_dir, is_symlink);
                    let name_matches =
                        trimmed.is_empty() || name.to_ascii_lowercase().contains(&trimmed);
                    let kind_matches = filter_kind.is_none_or(|k| k == kind);
                    if name_matches && kind_matches {
                        results.push(DirEntryItem {
                            name,
                            path: path.clone(),
                            is_dir,
                            is_symlink,
                            is_archive_entry: false,
                            is_trashed: false,
                            size_bytes: if is_dir { 0 } else { meta.len() },
                            modified_epoch_s: meta.modified().map(system_time_epoch_s).unwrap_or(0),
                            mode: {
                                use std::os::unix::fs::PermissionsExt;
                                meta.permissions().mode() & 0o7777
                            },
                            uid: {
                                use std::os::unix::fs::MetadataExt;
                                meta.uid()
                            },
                            gid: {
                                use std::os::unix::fs::MetadataExt;
                                meta.gid()
                            },
                            kind,
                            trash_original: None,
                            symlink_target: if is_symlink {
                                fs::read_link(&path).ok()
                            } else {
                                None
                            },
                        });
                    }
                    if recursive && is_dir && depth < MAX_SEARCH_DEPTH {
                        stack.push((path, depth + 1));
                    }
                }
            }
            if !cancel_bg.load(Ordering::Acquire) {
                let _ = tx.send((gen, results));
            }
        });
    }

    /// Returns fresh results only if their generation matches the latest active search.
    pub fn poll(&mut self) -> Option<Vec<DirEntryItem>> {
        let rx = self.rx.as_ref()?;
        match rx.try_recv() {
            Ok((gen, items)) if gen == self.generation => {
                self.running = false;
                self.rx = None;
                self.cancel = None;
                Some(items)
            }
            Ok(_) => None, // Reject stale result.
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.running = false;
                self.rx = None;
                self.cancel = None;
                None
            }
        }
    }
}
