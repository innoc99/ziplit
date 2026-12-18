use crate::messages::t;
use std::{
    ffi::OsString,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};
use ziplit::{
    archive::{self, Destination, edit},
    formats::ArchiveSet,
};

pub enum Job {
    Create(Vec<PathBuf>),
    Extract(Vec<PathBuf>),
    Add(PathBuf, Vec<PathBuf>),
}

pub fn request(args: &[OsString]) -> Option<Job> {
    if let Some((path, files)) = crate::add_request(args) {
        return Some(Job::Add(path, files));
    }
    let (flag, rest) = args.split_first()?;
    let items = if rest.first().is_some_and(|v| v == "--") {
        &rest[1..]
    } else {
        rest
    };
    if items.is_empty() || items.iter().any(|p| !std::path::Path::new(p).is_absolute()) {
        return None;
    }
    let paths = items.iter().map(PathBuf::from).collect();
    if flag == "--create-zip" {
        Some(Job::Create(paths))
    } else if flag == "--extract-smart" {
        Some(Job::Extract(paths))
    } else {
        None
    }
}

impl Job {
    fn execute(
        &self,
        cancel: &AtomicBool,
        mut ask: impl FnMut(&std::path::Path, bool) -> Option<String>,
        mut progress: impl FnMut(usize, u64, u8),
    ) -> anyhow::Result<usize> {
        if let Self::Create(paths) = self {
            return Ok(
                archive::create_beside_with_suffix(paths, cancel, progress, |n| {
                    t(" 외 {n}개").replace("{n}", &n.to_string())
                })?
                .skipped,
            );
        }
        let mut files = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let edit = match self {
            Self::Extract(paths) => {
                for path in paths {
                    anyhow::ensure!(!cancel.load(Relaxed), "작업을 취소했어요.");
                    if seen.insert(ArchiveSet::identify(path)?.first.canonicalize()?) {
                        files.push(path)
                    }
                }
                None
            }
            Self::Add(path, sources) => {
                files.push(path);
                Some((
                    edit::revision(path)?,
                    edit::Edit::Add {
                        folder: String::new(),
                        sources: sources.clone(),
                    },
                ))
            }
            Self::Create(_) => unreachable!(),
        };
        let (mut count, mut bytes, mut skipped) = (0, 0, 0);
        for (i, path) in files.iter().enumerate() {
            let mut password = None;
            loop {
                anyhow::ensure!(!cancel.load(Relaxed), "작업을 취소했어요.");
                let update = |n, b, p: u8| {
                    progress(
                        count + n,
                        bytes + b,
                        ((100 * i + usize::from(p)) / files.len()) as u8,
                    )
                };
                let result = match &edit {
                    Some((revision, action)) => {
                        edit::edit_zip(path, revision, action, password.as_deref(), cancel, update)
                    }
                    None => archive::extract_configured(
                        path,
                        &[],
                        Destination::Smart,
                        cancel,
                        Default::default(),
                        password.as_deref(),
                        update,
                    ),
                };
                match result {
                    Ok(done) => {
                        count += done.count;
                        bytes += done.bytes;
                        skipped += done.skipped;
                        break;
                    }
                    Err(err) => {
                        let invalid = archive::invalid_password(&err);
                        if cancel.load(Relaxed)
                            || (!invalid && !err.is::<archive::PasswordRequired>())
                        {
                            return Err(err);
                        }
                        password = ask(path, invalid);
                        if password.is_none() {
                            cancel.store(true, Relaxed);
                            anyhow::bail!("작업을 취소했어요.")
                        }
                    }
                }
            }
        }
        Ok(skipped)
    }
}

#[cfg_attr(test, allow(dead_code))]
mod native;
#[cfg(target_os = "macos")]
pub use native::run;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn password_retry_and_cancel() -> anyhow::Result<()> {
        use std::io::Write;
        let temp = tempfile::tempdir()?;
        let path = temp.path().join("protected.zip");
        let mut writer = zip::ZipWriter::new(std::fs::File::create(&path)?);
        writer.start_file(
            "inside.txt",
            zip::write::SimpleFileOptions::default()
                .with_aes_encryption(zip::AesMode::Aes256, " pass "),
        )?;
        writer.write_all(b"ok")?;
        writer.finish()?;
        let job = request(&["--extract-smart".into(), path.into_os_string()]).unwrap();
        let cancelled = AtomicBool::new(false);
        assert!(job.execute(&cancelled, |_, _| None, |_, _, _| {}).is_err());
        assert!(cancelled.load(Relaxed));
        let mut attempts = vec![];
        job.execute(
            &AtomicBool::new(false),
            |_, invalid| {
                attempts.push(invalid);
                assert!(attempts.len() <= 2);
                Some(if invalid { " pass " } else { "wrong" }.to_owned())
            },
            |_, _, _| {},
        )?;
        assert_eq!(attempts, [false, true]);
        assert_eq!(std::fs::read(temp.path().join("inside.txt"))?, b"ok");
        Ok(())
    }

    #[test]
    fn finder_jobs() -> anyhow::Result<()> {
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("공백 & test.txt");
        std::fs::write(&source, b"ok")?;
        let args = |flag: &str, path: &std::path::Path| {
            vec![
                OsString::from(flag),
                "--".into(),
                path.as_os_str().to_owned(),
            ]
        };
        assert!(request(&[source.clone().into_os_string()]).is_none());
        assert!(request(&args("--create-zip", std::path::Path::new("relative"))).is_none());
        let cancel = AtomicBool::new(false);
        let perform = |job: Job| job.execute(&cancel, |_, _| panic!(), |_, _, _| {});
        perform(request(&args("--create-zip", &source)).unwrap())?;
        let zip = source.with_extension("zip");
        let extra = temp.path().join("extra.txt");
        std::fs::write(&extra, b"added")?;
        let mut add = args("--add-to-zip", &zip);
        add.push(extra.into_os_string());
        perform(request(&add).unwrap())?;
        let extract = request(&args("--extract-smart", &zip)).unwrap();
        perform(extract)?;
        assert_eq!(
            std::fs::read(zip.with_extension("").join("extra.txt"))?,
            b"added"
        );
        cancel.store(true, Relaxed);
        assert!(perform(request(&args("--extract-smart", &zip)).unwrap()).is_err());
        Ok(())
    }
}
