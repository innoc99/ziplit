use super::*;

#[derive(Clone, Copy, Default, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Conflict {
    Skip,
    #[default]
    Rename,
    Overwrite,
}

/// 합칠 폴더와 같은 볼륨에서 압축 데이터를 끝까지 확인한 뒤 항목별로 게시해요.
pub fn extract_into(
    source: &Path,
    items: &[String],
    destination: &Path,
    conflict: Conflict,
    cancel: &AtomicBool,
    policy: Performance,
    password: Option<&str>,
    mut notify: impl FnMut(usize, u64, u8),
) -> Result<(Summary, usize)> {
    let root = destination.canonicalize()?;
    ensure!(root.is_dir(), "저장 위치를 확인해 주세요.");
    let set = ArchiveSet::identify(source)?;
    let originals = set
        .sources()
        .iter()
        .map(fs::canonicalize)
        .collect::<io::Result<Vec<_>>>()?;
    let temp = tempfile::tempdir_in(&root)?;
    let mut links = links::Plan::default();
    let mut report = extract_members(
        source,
        items,
        Destination::Named(temp.path()),
        cancel,
        policy,
        password,
        mac_metadata::included(),
        Some(&mut links),
        |n, b, p| notify(n, b, p.min(99)),
    )?;
    let mut skipped = 0;
    let mut changed = HashSet::new();
    for entry in fs::read_dir(&report.path)? {
        let entry = entry?;
        merge(
            &entry.path(),
            &root.join(entry.file_name()),
            conflict,
            cancel,
            &originals,
            !set.tracks_all_sources(),
            &mut skipped,
            &mut changed,
        )?;
    }
    let (made, omitted) = links.restore(&root, cancel, &changed)?;
    report.count += made;
    skipped += omitted;
    report.path = root;
    notify(report.count, report.bytes, 100);
    Ok((report, skipped))
}

fn merge(
    source: &Path,
    wanted: &Path,
    conflict: Conflict,
    cancel: &AtomicBool,
    originals: &[PathBuf],
    korean: bool,
    skipped: &mut usize,
    changed: &mut HashSet<PathBuf>,
) -> Result<()> {
    let directory = source.is_dir();
    let mut target = wanted.to_owned();
    for n in 2u64.. {
        check_cancel(cancel)?;
        let existing = match fs::symlink_metadata(&target) {
            Ok(meta) => Some(meta),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        if directory
            && existing
                .as_ref()
                .is_some_and(|m| m.is_dir() && !is_reparse(m))
        {
            break;
        }
        if let Some(meta) = existing {
            if !matches!(conflict, Conflict::Overwrite) {
                changed.insert(wanted.to_owned());
            }
            match conflict {
                Conflict::Skip => {
                    *skipped += 1;
                    return Ok(());
                }
                Conflict::Rename => {
                    let stem = if directory {
                        wanted.file_name()
                    } else {
                        wanted.file_stem()
                    }
                    .context("파일 이름을 읽을 수 없어요.")?;
                    let mut name = stem.to_os_string();
                    name.push(format!(" ({n})"));
                    if !directory && let Some(ext) = wanted.extension() {
                        name.push(".");
                        name.push(ext);
                    }
                    target = wanted.with_file_name(name);
                    continue;
                }
                Conflict::Overwrite => {
                    ensure!(
                        !directory && meta.is_file() && !is_reparse(&meta),
                        "대상에 같은 이름이 있어요. {}",
                        target.display()
                    );
                    let actual = target.canonicalize()?;
                    ensure!(
                        !originals.contains(&actual)
                            && !(korean && crate::format_name::format(&actual).is_some()),
                        "원본 압축 파일을 덮어쓸 수 없어요."
                    );
                    fs::rename(source, &target)?;
                    return Ok(());
                }
            }
        }
        if directory {
            match fs::create_dir(&target) {
                Ok(()) => break,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        } else {
            // TempPath가 소유한 스테이징 파일만 이동하며 기존 대상은 원자적으로 보호해요.
            let staged = TempPath::try_from_path(source)?;
            staged.persist_noclobber(&target).map_err(|e| e.error)?;
            return Ok(());
        }
    }
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        merge(
            &entry.path(),
            &target.join(entry.file_name()),
            conflict,
            cancel,
            originals,
            korean,
            skipped,
            changed,
        )?;
    }
    Ok(())
}
