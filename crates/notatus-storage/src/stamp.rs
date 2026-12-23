//! Noticing that project files changed since this app last read or wrote them.
//!
//! Projects live in folders that other tools write to: `git pull`, `dvc
//! checkout`, a script, or a second window. A save replaces whole files, so
//! without this check it would silently undo what those tools brought in.
//!
//! There is no lock file, because the tools that matter would not honor one.

use crate::{PROJECT_FILES, StorageError};
use std::collections::hash_map::DefaultHasher;
use std::fs::{self, File, Metadata};
use std::hash::Hasher as _;
use std::io::Read as _;
use std::path::Path;
use std::time::SystemTime;

/// What the project files looked like at one moment, in the order of
/// [`PROJECT_FILES`]. Kept in memory only, never on disk.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProjectStamp {
    files: [Option<FileStamp>; PROJECT_FILES.len()],
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct FileStamp {
    len: u64,
    modified: Option<SystemTime>,
    hash: u64,
}

impl ProjectStamp {
    /// Reads the files in `root`. Take it before loading them: a change that
    /// lands in between is then noticed later instead of missed.
    pub(crate) fn of_folder(root: &Path) -> Result<Self, StorageError> {
        let mut stamp = Self::default();
        for (slot, name) in stamp.files.iter_mut().zip(PROJECT_FILES) {
            *slot = FileStamp::of(&root.join(name))?;
        }
        Ok(stamp)
    }

    /// Records `file`, which holds or is about to become the project file
    /// `name`. Renaming a file keeps everything a stamp looks at.
    pub(crate) fn record(&mut self, name: &str, file: &Path) -> Result<(), StorageError> {
        if let Some(index) = PROJECT_FILES.iter().position(|known| *known == name) {
            self.files[index] = FileStamp::of(file)?;
        }
        Ok(())
    }

    /// The project files in `root` whose contents are not the stamped ones.
    /// Reads only the files whose size or time moved, so asking is cheap.
    pub(crate) fn changed_files(&self, root: &Path) -> Result<Vec<&'static str>, StorageError> {
        let mut changed = Vec::new();
        for (before, name) in self.files.iter().zip(PROJECT_FILES) {
            let path = root.join(name);
            let same = match (before, metadata(&path)?) {
                (None, None) => true,
                (Some(before), Some(now)) => {
                    before.len == now.len()
                        && (before.modified.is_some() && before.modified == now.modified().ok()
                            || FileStamp::of(&path)?.is_some_and(|now| now.hash == before.hash))
                }
                _ => false,
            };
            if !same {
                changed.push(name);
            }
        }
        Ok(changed)
    }
}

impl FileStamp {
    fn of(path: &Path) -> Result<Option<Self>, StorageError> {
        let Some(metadata) = metadata(path)? else {
            return Ok(None);
        };
        let hash = hash_file(path).map_err(|source| StorageError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Ok(Some(Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
            hash,
        }))
    }
}

fn metadata(path: &Path) -> Result<Option<Metadata>, StorageError> {
    match fs::metadata(path) {
        Ok(metadata) => Ok(Some(metadata)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(StorageError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

fn hash_file(path: &Path) -> std::io::Result<u64> {
    let mut file = File::open(path)?;
    let mut hasher = DefaultHasher::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(hasher.finish()),
            read => hasher.write(&buffer[..read]),
        }
    }
}
