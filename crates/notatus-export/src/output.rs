//! Writing exports without touching files the export did not write.
//!
//! Every export folder holds a marker listing the files Notatus put there.
//! The next export replaces those, keeps other files, and refuses to start
//! when it would have to delete one of them.

use crate::ExportError;
use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

/// Name of the file that marks a folder as a Notatus export and lists the
/// files the next export may replace.
pub(crate) const EXPORT_MARKER: &str = ".notatus-export";
const MARKER_TEXT: &str = "\
Notatus wrote the files listed below and replaces them on the next export.
It keeps any other file in this folder.
";

/// The files a marker lists.
enum Marker {
    Lists(BTreeSet<String>),
    /// Written before markers listed files.
    ListsNothing,
}

impl Marker {
    fn read(folder: &Path) -> Option<Self> {
        let path = folder.join(EXPORT_MARKER);
        // A link is not a marker: exports only write plain files.
        if !fs::symlink_metadata(&path).ok()?.is_file() {
            return None;
        }
        let contents = fs::read_to_string(path).ok()?;
        let files: BTreeSet<String> = contents
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
        Some(if files.is_empty() {
            Self::ListsNothing
        } else {
            Self::Lists(files)
        })
    }

    fn covers(&self, file: &str) -> bool {
        match self {
            Self::Lists(files) => files.contains(file) || is_disposable(file),
            Self::ListsNothing => true,
        }
    }
}

/// Whether other programs leave `file` in the folders of an export by
/// themselves: Ultralytics its caches of labels and images, which an export
/// makes out of date, and file managers their view settings.
fn is_disposable(file: &str) -> bool {
    let name = file.rsplit('/').next().unwrap_or(file);
    (file.starts_with("labels/") && name.ends_with(".cache"))
        || (file.starts_with("images/") && name.ends_with(".npy"))
        || matches!(name, ".DS_Store" | "Thumbs.db" | "desktop.ini")
}

/// Marks `folder` as an export made of `files`, given with `/` separators.
fn write_marker(folder: &Path, files: &BTreeSet<String>) -> Result<(), ExportError> {
    let mut contents = MARKER_TEXT.to_string();
    for file in files {
        // Quoted, as a file name can hold a line break.
        contents.push_str(&serde_json::Value::from(file.as_str()).to_string());
        contents.push('\n');
    }
    replace_file(&folder.join(EXPORT_MARKER), &contents)
}

/// The files under `folder/entry`, or `entry` itself when it is one, with `/`
/// separators and relative to `folder`. Links are listed, not followed.
fn files_under(folder: &Path, entry: &str, files: &mut BTreeSet<String>) -> io::Result<()> {
    let path = folder.join(entry);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_dir() => {
            for child in fs::read_dir(path)? {
                let name = child?.file_name();
                files_under(
                    folder,
                    &format!("{entry}/{}", name.to_string_lossy()),
                    files,
                )?;
            }
        }
        Ok(_) => {
            files.insert(entry.to_string());
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    Ok(())
}

/// Whether an export can go to `folder` by replacing its `entries`, the files
/// and folders at its top that the export writes.
pub(crate) fn ensure_replaceable(folder: &Path, entries: &[&str]) -> Result<(), ExportError> {
    let taken = |path: PathBuf| Err(ExportError::OutputExists { path });
    let marker = match fs::symlink_metadata(folder) {
        Err(_) => return Ok(()),
        Ok(metadata) if metadata.is_dir() => Marker::read(folder),
        Ok(_) => return taken(folder.to_path_buf()),
    };
    let mut files = BTreeSet::new();
    for entry in entries {
        files_under(folder, entry, &mut files).map_err(|source| ExportError::Io {
            path: folder.join(entry),
            source,
        })?;
    }
    let foreign = files
        .iter()
        .find(|file| !marker.as_ref().is_some_and(|marker| marker.covers(file)));
    match foreign {
        Some(file) => taken(folder.join(file)),
        None => Ok(()),
    }
}

/// [`ensure_replaceable`] for an export that fills a folder of its own: one
/// that holds anything else and no marker is somebody else's.
pub(crate) fn ensure_own_folder(folder: &Path, entries: &[&str]) -> Result<(), ExportError> {
    let holds_something = fs::read_dir(folder).is_ok_and(|mut files| files.next().is_some());
    if holds_something && Marker::read(folder).is_none() {
        return Err(ExportError::OutputExists {
            path: folder.to_path_buf(),
        });
    }
    ensure_replaceable(folder, entries)
}

/// Writes `files`, given as names and contents, straight into `folder`. Each
/// is complete or untouched, and none that Notatus did not write is replaced.
pub(crate) fn write_files(folder: &Path, files: &[(&str, &str)]) -> Result<(), ExportError> {
    let names: Vec<_> = files.iter().map(|(name, _)| *name).collect();
    ensure_replaceable(folder, &names)?;
    create_dir_all(folder)?;
    // Before the files, so that one written by an export that then fails is
    // still known to be ours.
    write_marker(folder, &names.iter().map(ToString::to_string).collect())?;
    for (name, contents) in files {
        replace_file(&folder.join(name), contents)?;
    }
    Ok(())
}

/// Replaces the file at `path` in one step. A link there is itself replaced
/// and never followed, as someone else may have put it in a shared folder to
/// have the export overwrite what it points to.
fn replace_file(path: &Path, contents: &str) -> Result<(), ExportError> {
    let staged = hidden_sibling(path, "tmp");
    let write = || {
        match fs::remove_file(&staged) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        let mut file = fs::File::create_new(&staged)?;
        file.write_all(contents.as_bytes())?;
        fs::rename(&staged, path)
    };
    write().map_err(|source| {
        let _ = fs::remove_file(&staged);
        ExportError::Io {
            path: path.to_path_buf(),
            source,
        }
    })
}

/// A hidden folder next to the export target, deleted unless swapped in.
pub(crate) struct StagingDir {
    pub(crate) path: PathBuf,
}

impl StagingDir {
    pub(crate) fn create_beside(target: &Path) -> Result<Self, ExportError> {
        let path = hidden_sibling(target, "tmp");
        if path.exists() {
            fs::remove_dir_all(&path).map_err(|source| ExportError::Io {
                path: path.clone(),
                source,
            })?;
        }
        create_dir_all(&path)?;
        Ok(Self { path })
    }

    /// Moves the staged `entries` to `target`, replacing those of an earlier
    /// export there and keeping everything else.
    pub(crate) fn replace(self, target: &Path, entries: &[&str]) -> Result<(), ExportError> {
        let mut files = BTreeSet::new();
        for entry in entries {
            files_under(&self.path, entry, &mut files).map_err(|source| ExportError::Io {
                path: self.path.join(entry),
                source,
            })?;
        }
        write_marker(&self.path, &files)?;

        // Again, as copying the images can take minutes.
        ensure_own_folder(target, entries)?;
        let failed = |source| ExportError::Io {
            path: target.to_path_buf(),
            source,
        };
        if fs::symlink_metadata(target).is_err() {
            return fs::rename(&self.path, target).map_err(failed);
        }
        let retired = hidden_sibling(target, "old");
        // Fails if it exists, so nothing is moved into a folder or link that
        // this export did not make.
        fs::create_dir(&retired).map_err(|source| ExportError::Io {
            path: retired.clone(),
            source,
        })?;
        let swapped = [&[EXPORT_MARKER], entries].concat();
        match swap_entries(&self.path, target, &retired, &swapped) {
            Ok(()) => {
                let _ = fs::remove_dir_all(&retired);
                Ok(())
            }
            Err(source) => {
                // Only when empty: anything still in it could not be put
                // back and must not be lost.
                let _ = fs::remove_dir(&retired);
                Err(failed(source))
            }
        }
    }
}

impl Drop for StagingDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Moves `entries` from `target` to `retired` and from `staged` to `target`.
/// When one cannot be moved, puts the earlier ones back.
fn swap_entries(staged: &Path, target: &Path, retired: &Path, entries: &[&str]) -> io::Result<()> {
    let mut moves = Vec::new();
    for entry in entries {
        for (from, to) in [(target, retired), (staged, target)] {
            let (from, to) = (from.join(entry), to.join(entry));
            if fs::symlink_metadata(&from).is_err() {
                continue;
            }
            if let Err(error) = fs::rename(&from, &to) {
                for (from, to) in moves.iter().rev() {
                    let _ = fs::rename(to, from);
                }
                return Err(error);
            }
            moves.push((from, to));
        }
    }
    Ok(())
}

/// A hidden path beside `target`, so moving between them is a rename.
fn hidden_sibling(target: &Path, kind: &str) -> PathBuf {
    let name = target
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "export".to_string());
    target.with_file_name(format!(".{name}.notatus-{kind}-{}", std::process::id()))
}

pub(crate) fn create_dir_all(path: &Path) -> Result<(), ExportError> {
    fs::create_dir_all(path).map_err(|source| ExportError::Io {
        path: path.to_path_buf(),
        source,
    })
}

pub(crate) fn write_file(path: &Path, contents: &str) -> Result<(), ExportError> {
    fs::write(path, contents).map_err(|source| ExportError::Io {
        path: path.to_path_buf(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_swap_that_fails_halfway_puts_everything_back() {
        let dir = tempfile::tempdir().unwrap();
        let [staged, target, retired] = ["staged", "target", "retired"].map(|name| {
            let path = dir.path().join(name);
            fs::create_dir(&path).unwrap();
            path
        });
        fs::write(staged.join("a.txt"), "new").unwrap();
        fs::write(target.join("a.txt"), "old").unwrap();
        fs::create_dir(target.join("b")).unwrap();
        fs::write(target.join("b/c.txt"), "old").unwrap();

        // `retired` has no folder `b` to move `b/c.txt` into.
        swap_entries(&staged, &target, &retired, &["a.txt", "b/c.txt"]).unwrap_err();

        assert_eq!(fs::read_to_string(target.join("a.txt")).unwrap(), "old");
        assert_eq!(fs::read_to_string(target.join("b/c.txt")).unwrap(), "old");
        assert_eq!(fs::read_to_string(staged.join("a.txt")).unwrap(), "new");
        assert_eq!(fs::read_dir(&retired).unwrap().count(), 0);
    }

    #[test]
    fn an_export_from_before_the_list_is_still_replaced() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join(EXPORT_MARKER),
            "This folder was written by Notatus and is replaced by the next export.\n",
        )
        .unwrap();
        fs::write(dir.path().join("data.yaml"), "old").unwrap();

        ensure_replaceable(dir.path(), &["data.yaml"]).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn links_in_the_folder_are_never_written_through() {
        let dir = tempfile::tempdir().unwrap();
        let private = dir.path().join("private.txt");
        fs::write(&private, "\"annotations.json\"\n").unwrap();
        let folder = dir.path().join("coco");
        fs::create_dir(&folder).unwrap();
        let link = |name: &str| {
            std::os::unix::fs::symlink(&private, folder.join(name)).unwrap();
        };
        link(EXPORT_MARKER);
        let staged = hidden_sibling(&folder.join("annotations.json"), "tmp");
        link(staged.file_name().unwrap().to_str().unwrap());

        write_files(&folder, &[("annotations.json", "{}")]).unwrap();

        assert_eq!(
            fs::read_to_string(&private).unwrap(),
            "\"annotations.json\"\n"
        );
        assert_eq!(
            fs::read_to_string(folder.join("annotations.json")).unwrap(),
            "{}"
        );

        // A linked marker vouches for nothing.
        fs::remove_file(folder.join(EXPORT_MARKER)).unwrap();
        link(EXPORT_MARKER);
        ensure_replaceable(&folder, &["annotations.json"]).unwrap_err();
    }
}
