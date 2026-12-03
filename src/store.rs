//! Local history, as IntelliJ IDEA has it: what files were, kept on this
//! machine whatever Git knows, with labels on moments that matter.
//!
//! Texts are stored once, by their hash, in `blobs/`; each file has its list
//! of revisions in `files/`. Old revisions go by working days (days the file
//! changed), and the oldest of all when the whole grows too big.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Bigger texts are not kept.
const MAX_TEXT: usize = 5 * 1024 * 1024;
/// How much the history takes on the disk at most.
pub const MAX_BYTES: u64 = 512 * 1024 * 1024;

/// How much the history may take (the settings), in bytes.
static MAX: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(MAX_BYTES);

pub fn set_max_bytes(bytes: u64) {
    MAX.store(bytes, std::sync::atomic::Ordering::Relaxed);
}

pub fn max_bytes() -> u64 {
    MAX.load(std::sync::atomic::Ordering::Relaxed)
}

/// The folders left out (the settings): names, or paths.
static EXCLUDED: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

/// `names`: folders separated by commas.
pub fn set_excluded(names: &str) {
    if let Ok(mut list) = EXCLUDED.write() {
        *list = names
            .split(',')
            .map(|n| n.trim().trim_end_matches('/').to_string())
            .filter(|n| !n.is_empty())
            .collect();
    }
}

/// Whether nothing is kept of this file: a folder of its path is left out,
/// by its name or as the start of its path.
pub fn is_excluded(path: &Path) -> bool {
    let list = EXCLUDED.read().map(|l| l.clone()).unwrap_or_default();
    list.iter().any(|entry| {
        if entry.contains('/') || entry.contains('\\') {
            path.starts_with(entry)
        } else {
            path.parent().is_some_and(|dir| {
                dir.components()
                    .any(|c| c.as_os_str().to_string_lossy() == entry.as_str())
            })
        }
    })
}
/// Labels kept at most.
const MAX_LABELS: usize = 500;
const DAY: i64 = 24 * 60 * 60;
/// Whatever the working days, nothing is kept longer than this.
const MAX_AGE_DAYS: i64 = 365;

/// Writing goes one at a time: two lists read, changed and written back at
/// once would lose what one of them added.
static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn writing() -> std::sync::MutexGuard<'static, ()> {
    WRITING.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revision {
    /// Seconds since the epoch.
    pub time: i64,
    /// The hash of the text.
    pub blob: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct FileRecord {
    pub path: PathBuf,
    pub revisions: Vec<Revision>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Label {
    pub time: i64,
    pub name: String,
    /// Put by the app (a commit), not by hand.
    pub auto: bool,
}

/// A line of the history of a file or a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    Revision {
        path: PathBuf,
        time: i64,
        blob: String,
    },
    Label(Label),
}

impl Row {
    pub fn time(&self) -> i64 {
        match self {
            Row::Revision { time, .. } => *time,
            Row::Label(label) => label.time,
        }
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn hash(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(64);
    for byte in Sha256::digest(bytes) {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}

/// Writes a file readable by its owner only (copies of private files).
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)?.write_all(bytes)
}

fn write_atomically(path: &Path, bytes: &[u8]) -> Option<()> {
    let temporary = path.with_extension("tmp");
    write_private(&temporary, bytes).ok()?;
    std::fs::rename(&temporary, path).ok()
}

/// Where the history is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn at(dir: PathBuf) -> Self {
        Store { dir }
    }

    fn file_path(&self, path: &Path) -> PathBuf {
        let name = hash(path.to_string_lossy().as_bytes());
        self.dir.join("files").join(format!("{name}.json"))
    }

    fn labels_path(&self) -> PathBuf {
        self.dir.join("labels.json")
    }

    /// Keeps a text of a file, unless it is what was kept last.
    pub fn record(&self, path: &Path, text: &str, time: i64) -> Option<()> {
        if text.len() > MAX_TEXT || text.as_bytes().contains(&0) || is_excluded(path) {
            return None;
        }
        let blob = hash(text.as_bytes());
        let _writing = writing();
        let mut record = self.file(path);
        if record.revisions.last().is_some_and(|r| r.blob == blob) {
            return Some(());
        }
        std::fs::create_dir_all(self.dir.join("blobs")).ok()?;
        std::fs::create_dir_all(self.dir.join("files")).ok()?;
        let stored = self.dir.join("blobs").join(&blob);
        if !stored.exists() {
            write_atomically(&stored, text.as_bytes())?;
        }
        record.path = path.to_path_buf();
        record.revisions.push(Revision { time, blob });
        let json = serde_json::to_vec(&record).ok()?;
        write_atomically(&self.file_path(path), &json)
    }

    /// Keeps the text of a file as it is on the disk.
    pub fn record_file(&self, path: &Path, time: i64) -> Option<()> {
        let bytes = std::fs::read(path).ok()?;
        self.record(path, std::str::from_utf8(&bytes).ok()?, time)
    }

    /// The history of a file, or of every file in a folder, follows it to a
    /// new path.
    pub fn rename_tree(&self, from: &Path, to: &Path) {
        let _writing = writing();
        for mut record in self.all_files() {
            let Ok(rest) = record.path.strip_prefix(from) else {
                continue;
            };
            let new = if rest.as_os_str().is_empty() {
                to.to_path_buf()
            } else {
                to.join(rest)
            };
            let old_file = self.file_path(&record.path);
            record.path = new;
            let mut moved = self.file(&record.path);
            moved.path = record.path.clone();
            moved.revisions.extend(record.revisions);
            moved.revisions.sort_by_key(|r| r.time);
            if let Ok(json) = serde_json::to_vec(&moved) {
                if write_atomically(&self.file_path(&moved.path), &json).is_some() {
                    let _ = std::fs::remove_file(old_file);
                }
            }
        }
    }

    pub fn file(&self, path: &Path) -> FileRecord {
        std::fs::read(self.file_path(path))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    /// Every file known, gone or not.
    fn all_files(&self) -> Vec<FileRecord> {
        let Ok(entries) = std::fs::read_dir(self.dir.join("files")) else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .filter_map(|e| std::fs::read(e.path()).ok())
            .filter_map(|bytes| serde_json::from_slice(&bytes).ok())
            .collect()
    }

    pub fn text(&self, blob: &str) -> Option<String> {
        // A name from the index, never a path.
        if !blob.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        std::fs::read_to_string(self.dir.join("blobs").join(blob)).ok()
    }

    pub fn labels(&self) -> Vec<Label> {
        std::fs::read(self.labels_path())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn put_label(&self, name: &str, auto: bool, time: i64) -> Option<()> {
        let _writing = writing();
        let mut labels = self.labels();
        labels.push(Label {
            time,
            name: name.to_string(),
            auto,
        });
        let extra = labels.len().saturating_sub(MAX_LABELS);
        labels.drain(..extra);
        std::fs::create_dir_all(&self.dir).ok()?;
        write_atomically(&self.labels_path(), &serde_json::to_vec(&labels).ok()?)
    }

    /// The history of a file or of what a folder holds, latest first, labels
    /// included from the first revision on.
    pub fn rows(&self, scope: &Path) -> Vec<Row> {
        let mut rows: Vec<Row> = self
            .all_files()
            .into_iter()
            .filter(|f| f.path.starts_with(scope))
            .flat_map(|f| {
                let path = f.path;
                f.revisions.into_iter().map(move |r| Row::Revision {
                    path: path.clone(),
                    time: r.time,
                    blob: r.blob,
                })
            })
            .collect();
        let oldest = rows.iter().map(Row::time).min();
        if let Some(oldest) = oldest {
            rows.extend(
                self.labels()
                    .into_iter()
                    .filter(|l| l.time >= oldest)
                    .map(Row::Label),
            );
        }
        // Stable: at the same second, what was put last comes first.
        rows.reverse();
        rows.sort_by_key(|r| std::cmp::Reverse(r.time()));
        rows
    }

    /// The text each file of a folder had at a moment, for those that have
    /// changed since.
    pub fn state_at(&self, scope: &Path, time: i64) -> Vec<(PathBuf, String)> {
        self.all_files()
            .into_iter()
            .filter(|f| f.path.starts_with(scope))
            .filter_map(|f| {
                let then = f.revisions.iter().rev().find(|r| r.time <= time)?;
                let last = f.revisions.last()?;
                if last.blob == then.blob {
                    return None;
                }
                Some((f.path.clone(), self.text(&then.blob)?))
            })
            .collect()
    }

    /// Forgets what is older than `days` working days (those a file changed
    /// on) or than `MAX_AGE_DAYS` calendar days, then the oldest of all while
    /// the history is over `max_bytes`.
    pub fn prune(&self, days: u32, max_bytes: u64) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        self.prune_at(days, max_bytes, now);
    }

    fn prune_at(&self, days: u32, max_bytes: u64, now: i64) {
        let _writing = writing();
        let mut files = self.all_files();
        let oldest_allowed = now - MAX_AGE_DAYS * DAY;
        for file in &mut files {
            let worked: BTreeSet<i64> = file.revisions.iter().map(|r| r.time / DAY).collect();
            let kept: BTreeSet<i64> = worked.into_iter().rev().take(days as usize).collect();
            file.revisions
                .retain(|r| kept.contains(&(r.time / DAY)) && r.time >= oldest_allowed);
        }
        // Each blob is measured once, then counted while a revision uses it.
        let mut uses: std::collections::HashMap<String, (u64, usize)> =
            std::collections::HashMap::new();
        let mut total = 0u64;
        for revision in files.iter().flat_map(|f| &f.revisions) {
            let entry = uses.entry(revision.blob.clone()).or_insert_with(|| {
                let len = std::fs::metadata(self.dir.join("blobs").join(&revision.blob))
                    .map_or(0, |m| m.len());
                total += len;
                (len, 0)
            });
            entry.1 += 1;
        }
        while total > max_bytes {
            let oldest = files
                .iter_mut()
                .filter(|f| !f.revisions.is_empty())
                .min_by_key(|f| f.revisions[0].time);
            match oldest {
                Some(file) => {
                    let revision = file.revisions.remove(0);
                    if let Some((len, count)) = uses.get_mut(&revision.blob) {
                        *count -= 1;
                        if *count == 0 {
                            total -= *len;
                        }
                    }
                }
                None => break,
            }
        }
        for file in &files {
            let at = self.file_path(&file.path);
            if file.revisions.is_empty() {
                let _ = std::fs::remove_file(at);
            } else if let Ok(json) = serde_json::to_vec(file) {
                let _ = write_atomically(&at, &json);
            }
        }
        let used: HashSet<&str> = files
            .iter()
            .flat_map(|f| f.revisions.iter().map(|r| r.blob.as_str()))
            .collect();
        if let Ok(entries) = std::fs::read_dir(self.dir.join("blobs")) {
            for entry in entries.filter_map(Result::ok) {
                if !used.contains(entry.file_name().to_string_lossy().as_ref()) {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
    }
}

// ─── What differs ───────────────────────────────────────────────────────────

/// A block of changes between a revision and the file now: lines that
/// follow one another and differ, as the editor's diff numbers them (its
/// arrows send the index of one).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// Lines of each text it covers.
    pub old: std::ops::Range<usize>,
    pub new: std::ops::Range<usize>,
}

fn split_lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// The blocks of changes from `old` to `new`, in order.
pub fn blocks(old: &str, new: &str) -> Vec<Block> {
    use similar::{ChangeTag, TextDiff};
    let diff = TextDiff::from_lines(old, new);
    let (mut at_old, mut at_new) = (0usize, 0usize);
    let mut out = Vec::new();
    let mut open: Option<Block> = None;
    for change in diff.iter_all_changes() {
        match change.tag() {
            ChangeTag::Equal => {
                out.extend(open.take());
                at_old += 1;
                at_new += 1;
            }
            tag => {
                let block = open.get_or_insert(Block {
                    old: at_old..at_old,
                    new: at_new..at_new,
                });
                if tag == ChangeTag::Delete {
                    at_old += 1;
                    block.old.end = at_old;
                } else {
                    at_new += 1;
                    block.new.end = at_new;
                }
            }
        }
    }
    out.extend(open);
    out
}

/// `new` with one block put back as `old` has it.
pub fn revert_block(old: &str, new: &str, block: &Block) -> String {
    let (old_lines, new_lines) = (split_lines(old), split_lines(new));
    let mut out = String::with_capacity(new.len());
    out.extend(new_lines[..block.new.start].iter().copied());
    out.extend(old_lines[block.old.clone()].iter().copied());
    out.extend(new_lines[block.new.end..].iter().copied());
    out
}

/// The diff from `old` to `new`, as the editor's diff reads it.
pub fn diff_for_view(name: &str, old: &str, new: &str) -> String {
    format!("diff --git a/{name} b/{name}\n{}", patch(name, old, new))
}

/// The way from `old` to `new`, as a patch of `name`.
pub fn patch(name: &str, old: &str, new: &str) -> String {
    similar::TextDiff::from_lines(old, new)
        .unified_diff()
        .context_radius(3)
        .header(&format!("a/{name}"), &format!("b/{name}"))
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().to_path_buf());
        (dir, store)
    }

    #[cfg(unix)]
    #[test]
    fn kept_copies_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, store) = store();
        store.record(Path::new("/p/.env"), "SECRET=1", 10);
        for sub in ["blobs", "files"] {
            for entry in std::fs::read_dir(dir.path().join(sub)).unwrap() {
                let mode = entry.unwrap().metadata().unwrap().permissions().mode();
                assert_eq!(mode & 0o077, 0, "{sub}");
            }
        }
    }

    #[test]
    fn a_text_is_kept_once_and_read_back() {
        let (_dir, store) = store();
        let path = Path::new("/p/a.rs");
        store.record(path, "one", 10);
        store.record(path, "one", 20);
        store.record(path, "two", 30);
        let revisions = store.file(path).revisions;
        assert_eq!(revisions.len(), 2);
        assert_eq!(store.text(&revisions[0].blob).as_deref(), Some("one"));
        assert_eq!(
            store.text("../secret"),
            None,
            "a blob is a hash, not a path"
        );
    }

    #[test]
    fn binary_and_huge_texts_are_left_out() {
        let (_dir, store) = store();
        let path = Path::new("/p/a.bin");
        assert_eq!(store.record(path, "a\0b", 1), None);
        assert_eq!(store.record(path, &"x".repeat(MAX_TEXT + 1), 1), None);
        assert!(store.file(path).revisions.is_empty());
    }

    #[test]
    fn a_folder_shows_its_files_and_the_labels_latest_first() {
        let (_dir, store) = store();
        store.put_label("too old", false, 1);
        store.record(Path::new("/p/a.rs"), "a", 10);
        store.record(Path::new("/p/sub/b.rs"), "b", 30);
        store.record(Path::new("/q/c.rs"), "c", 40);
        store.put_label("before", false, 20);
        let rows = store.rows(Path::new("/p"));
        let times: Vec<i64> = rows.iter().map(Row::time).collect();
        assert_eq!(times, [30, 20, 10]);
        assert!(matches!(&rows[1], Row::Label(l) if l.name == "before"));
    }

    #[test]
    fn a_deleted_file_stays_in_the_history_of_its_folder() {
        let (_dir, store) = store();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("gone.txt");
        std::fs::write(&file, "keep me").unwrap();
        store.record_file(&file, 5);
        std::fs::remove_file(&file).unwrap();
        let rows = store.rows(dir.path());
        assert!(matches!(&rows[0], Row::Revision { path, .. } if *path == file));
    }

    #[test]
    fn a_moment_gives_back_what_changed_since() {
        let (_dir, store) = store();
        let (a, b) = (Path::new("/p/a"), Path::new("/p/b"));
        store.record(a, "a1", 10);
        store.record(b, "b1", 10);
        store.record(a, "a2", 30);
        let state = store.state_at(Path::new("/p"), 20);
        assert_eq!(state, vec![(a.to_path_buf(), "a1".to_string())]);
    }

    #[test]
    fn old_working_days_go_and_their_texts_with_them() {
        let (_dir, store) = store();
        let path = Path::new("/p/a");
        // Three days of work, far apart: the days in between don't count.
        store.record(path, "day one", DAY);
        store.record(path, "day two", 100 * DAY);
        store.record(path, "day three", 200 * DAY);
        let gone = store.file(path).revisions[0].blob.clone();
        store.prune_at(2, MAX_BYTES, 200 * DAY);
        let kept = store.file(path).revisions;
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0].time, 100 * DAY);
        assert_eq!(store.text(&gone), None);
    }

    #[test]
    fn a_year_old_revision_goes_whatever_the_working_days() {
        let (_dir, store) = store();
        let path = Path::new("/p/a");
        store.record(path, "old", DAY);
        store.record(path, "new", 500 * DAY);
        store.prune_at(30, MAX_BYTES, 500 * DAY);
        assert_eq!(store.file(path).revisions.len(), 1);
    }

    #[test]
    fn the_oldest_goes_when_the_history_is_too_big() {
        let (_dir, store) = store();
        store.record(Path::new("/p/a"), "aaaaaaaaaa", 1);
        store.record(Path::new("/p/b"), "bbbbbbbbbb", 2);
        store.prune_at(30, 15, 10);
        assert!(store.file(Path::new("/p/a")).revisions.is_empty());
        assert_eq!(store.file(Path::new("/p/b")).revisions.len(), 1);
    }

    #[test]
    fn blocks_are_the_runs_of_changed_lines_and_each_goes_back_alone() {
        let old = "a\nb\nc\nd\ne\n";
        // A line replaced, one added near it, one removed further down.
        let new = "a\nB\nnew\nc\nd\n";
        let found = blocks(old, new);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].old.clone(), found[0].new.clone()), (1..2, 1..3));
        assert_eq!((found[1].old.clone(), found[1].new.clone()), (4..5, 5..5));
        assert_eq!(revert_block(old, new, &found[0]), "a\nb\nc\nd\n");
        assert_eq!(revert_block(old, new, &found[1]), "a\nB\nnew\nc\nd\ne\n");
        // Only added, only removed.
        assert_eq!(blocks("", "x\n")[0].new, 0..1);
        assert_eq!(blocks("x\n", "")[0].old, 0..1);
        assert!(blocks("same\n", "same\n").is_empty());
    }

    #[test]
    fn the_diff_for_the_view_starts_as_git_writes_it() {
        let text = diff_for_view("a.txt", "a\n", "b\n");
        assert!(text.starts_with("diff --git a/a.txt b/a.txt\n--- a/a.txt"));
    }

    #[test]
    fn one_change_is_put_back_and_the_others_stay() {
        let lines: Vec<String> = (0..30).map(|i| format!("line {i}\n")).collect();
        let old = lines.concat();
        let new = old
            .replace("line 2\n", "two\n")
            .replace("line 25\n", "twenty-five\n");
        let found = blocks(&old, &new);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].old.clone(), found[0].new.clone()), (2..3, 2..3));
        let back = revert_block(&old, &new, &found[1]);
        assert!(back.contains("line 25\n"));
        assert!(back.contains("two\n"), "the first change stays");
    }

    #[test]
    fn a_patch_names_the_file() {
        let text = patch("src/a.rs", "a\n", "b\n");
        assert!(text.contains("--- a/src/a.rs"));
        assert!(text.contains("-a\n+b\n"));
    }
}

#[cfg(test)]
mod excluded_tests {
    use super::*;

    #[test]
    fn a_folder_is_left_out_by_its_name_or_its_path_and_nothing_of_it_is_kept() {
        set_excluded(" vendor_x , /srv/secret/ ,");
        assert!(is_excluded(Path::new("/p/vendor_x/lib/a.js")));
        assert!(is_excluded(Path::new("/srv/secret/a.txt")));
        assert!(!is_excluded(Path::new("/p/src/vendor_x_not.js")));
        assert!(!is_excluded(Path::new("/p/src/a.js")));
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path().join("h"));
        assert!(store
            .record(Path::new("/p/vendor_x/lib/a.js"), "x", 1)
            .is_none());
        assert!(store.record(Path::new("/p/src/a.js"), "x", 1).is_some());
        set_excluded("");
        assert!(!is_excluded(Path::new("/p/vendor_x/lib/a.js")));
    }
}
