use super::*;

#[derive(Default)]
pub(super) struct Plan {
    targets: BTreeMap<PathBuf, bool>,
    pending: Vec<(PathBuf, Vec<u8>)>,
}

impl Plan {
    pub fn record(&mut self, path: &Path, directory: bool) {
        self.targets.insert(path.to_owned(), directory);
        for parent in path
            .ancestors()
            .skip(1)
            .filter(|p| !p.as_os_str().is_empty())
        {
            if self.targets.insert(parent.to_owned(), true).is_some() {
                break;
            }
        }
    }
    pub fn add(&mut self, path: PathBuf, data: Vec<u8>) {
        self.pending.push((path, data))
    }
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn restore(
        self,
        root: &Path,
        cancel: &AtomicBool,
        changed: &HashSet<PathBuf>,
    ) -> Result<(usize, usize)> {
        let conflict = |path: &Path| {
            !changed.is_empty() && root.join(path).ancestors().any(|p| changed.contains(p))
        };
        let total = self.len();
        let mut made = 0;
        let mut pending: Vec<_> = self
            .pending
            .into_iter()
            .filter_map(|(path, data)| {
                let (relative, target) = parse(&path, std::str::from_utf8(&data).ok()?)?;
                Some((path, relative, target))
            })
            .collect();
        // 실제로 만든 링크만 다음 단계의 경로 해석에 사용해요.
        let mut created = BTreeMap::<PathBuf, PathBuf>::new();
        for _ in 0..32 {
            let before = made;
            let mut retry = Vec::new();
            for (path, relative, target) in pending {
                check_cancel(cancel)?;
                let mut resolved = PathBuf::new();
                for part in &target {
                    resolved.push(part);
                    if let Some(actual) = created.get(&resolved) {
                        resolved = actual.clone();
                    }
                }
                let Some(&directory) = self.targets.get(&resolved) else {
                    retry.push((path, relative, target));
                    continue;
                };
                if conflict(&path)
                    || conflict(&resolved)
                    || path.starts_with(&resolved)
                    || !safe_target(root, &resolved, directory)
                {
                    continue;
                }
                parents(root, path.parent().unwrap())?;
                match create(&relative, &root.join(&path), directory) {
                    Ok(()) => {
                        made += 1;
                        created.insert(path, resolved);
                    }
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::PermissionDenied
                                | io::ErrorKind::AlreadyExists
                                | io::ErrorKind::Unsupported
                        ) || e.raw_os_error() == Some(1314) => {}
                    Err(e) => return Err(e.into()),
                }
            }
            if before == made || retry.is_empty() {
                break;
            }
            pending = retry;
        }
        Ok((made, total - made))
    }
}

fn safe_target(root: &Path, path: &Path, directory: bool) -> bool {
    let mut current = root.to_owned();
    for part in path {
        current.push(part);
        let Ok(meta) = fs::symlink_metadata(&current) else {
            return false;
        };
        if is_reparse(&meta) {
            return false;
        }
    }
    current.is_dir() == directory
}

// 상위 이동은 링크를 거치기 전, 압축 해제 루트 안에서만 허용해요.
fn parse(path: &Path, text: &str) -> Option<(PathBuf, PathBuf)> {
    let mut target = path.parent()?.to_owned();
    let mut relative = PathBuf::new();
    let mut descending = false;
    if text.starts_with(['/', '\\']) {
        return None;
    }
    for part in text.split(['/', '\\']) {
        match part {
            "" | "." => continue,
            ".." => {
                if descending || !target.pop() {
                    return None;
                }
            }
            _ => {
                checked_relative(part).ok()?;
                descending = true;
            }
        }
        relative.push(part);
        if part != ".." {
            target.push(part)
        }
    }
    Some((relative, target))
}

#[cfg(windows)]
fn create(target: &Path, path: &Path, directory: bool) -> io::Result<()> {
    use std::os::windows::fs::{symlink_dir, symlink_file};
    if directory {
        symlink_dir(target, path)
    } else {
        symlink_file(target, path)
    }
}
#[cfg(unix)]
fn create(target: &Path, path: &Path, _: bool) -> io::Result<()> {
    std::os::unix::fs::symlink(target, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn internal_and_unsafe_links() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("links.zip");
        let mut zip = ZipWriter::new(File::create(&source)?);
        let options = SimpleFileOptions::default();
        for (name, target) in [
            ("bin/tool", "../current/tool"),
            ("current", "lib"),
            ("bad", "../outside"),
            ("absolute", "C:/outside"),
            ("a", "b"),
            ("b", "a"),
            ("missing", "unknown"),
        ] {
            zip.add_symlink(name, target, options)?;
        }
        zip.start_file("lib/tool", options)?;
        zip.write_all(b"ok")?;
        zip.finish()?;
        let cancel = AtomicBool::new(false);
        let out = extract_configured(
            &source,
            &[],
            Destination::Named(temp.path()),
            &cancel,
            Default::default(),
            None,
            |_, _, _| {},
        )?;
        assert_eq!(out.skipped, 5);
        assert_eq!(fs::read(out.path.join("bin/tool"))?, b"ok");
        assert!(fs::read_link(out.path.join("current")).is_ok());
        assert!(fs::symlink_metadata(out.path.join("bad")).is_err());
        let merged = tempfile::tempdir()?;
        fs::create_dir(merged.path().join("lib"))?;
        fs::write(merged.path().join("lib/tool"), b"old")?;
        let (_, omitted) = extract_into(
            &source,
            &[],
            merged.path(),
            Conflict::Skip,
            &cancel,
            Default::default(),
            None,
            |_, _, _| {},
        )?;
        assert_eq!(omitted, 7);
        assert!(fs::read_link(merged.path().join("current")).is_ok());
        assert!(fs::symlink_metadata(merged.path().join("bin/tool")).is_err());
        assert_eq!(fs::read(merged.path().join("lib/tool"))?, b"old");
        Ok(())
    }
    #[test]
    #[ignore]
    fn sample_zip() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let source = PathBuf::from(std::env::var_os("ZIPLIT_SAMPLE").unwrap());
        let out = extract_configured(
            &source,
            &[],
            Destination::Named(temp.path()),
            &AtomicBool::new(false),
            Default::default(),
            None,
            |_, _, _| {},
        )?;
        assert_eq!(out.skipped, 0);
        let mut zip = open(&source)?;
        let mut links = 0;
        for i in 0..zip.len() {
            let entry = zip.by_index(i)?;
            if entry.is_symlink() {
                let p = out.path.join(normalize(&entry.name()?));
                fs::read_link(&p)?;
                assert!(p.canonicalize()?.starts_with(&out.path));
                links += 1;
            }
        }
        eprintln!("검증한 링크 {links}");
        assert!(links > 0);
        Ok(())
    }
}
