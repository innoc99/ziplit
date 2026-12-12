use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::archive::{Index, Modified};

pub struct Row {
    pub name: String,
    pub directory: bool,
    pub size: Option<u64>,
    pub packed: Option<u64>,
    pub modified: Option<Modified>,
    pub target: Target,
}

pub enum Target {
    Local(PathBuf),
    Member(String),
}

pub enum Location {
    Local(PathBuf),
    Archive {
        path: PathBuf,
        folder: String,
        index: Index,
    },
}

impl Location {
    pub fn load(path: PathBuf) -> Result<Self> {
        if path.is_dir() {
            Ok(Self::Local(path))
        } else {
            let index = Index::read(&path)?;
            Ok(Self::Archive {
                path,
                folder: String::new(),
                index,
            })
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::Local(path) => path.display().to_string(),
            Self::Archive { path, folder, .. } if folder.is_empty() => path.display().to_string(),
            Self::Archive { path, folder, .. } => format!("{} / {folder}", path.display()),
        }
    }

    pub fn rows(&self) -> Result<Vec<Row>> {
        match self {
            Self::Local(path) => {
                let mut rows = Vec::new();
                for item in fs::read_dir(path)? {
                    let item = item?;
                    let kind = item.file_type()?;
                    let metadata = item.metadata().ok();
                    rows.push(Row {
                        name: item.file_name().to_string_lossy().into_owned(),
                        directory: kind.is_dir(),
                        size: metadata
                            .as_ref()
                            .filter(|info| info.is_file())
                            .map(|info| info.len()),
                        packed: None,
                        modified: metadata
                            .and_then(|info| info.modified().ok())
                            .map(Modified::System),
                        target: Target::Local(item.path()),
                    });
                }
                rows.sort_unstable_by(|left, right| {
                    right
                        .directory
                        .cmp(&left.directory)
                        .then_with(|| left.name.cmp(&right.name))
                });
                Ok(rows)
            }
            Self::Archive { folder, index, .. } => Ok(index
                .children(folder)
                .iter()
                .map(|item| Row {
                    name: item.name.clone(),
                    directory: item.directory,
                    size: item.size,
                    packed: item.packed,
                    modified: item.modified,
                    target: Target::Member(item.path.clone()),
                })
                .collect()),
        }
    }

    pub fn local_dir(&self) -> &Path {
        match self {
            Self::Local(path) => path,
            Self::Archive { path, .. } => path.parent().unwrap_or(Path::new(".")),
        }
    }
}
