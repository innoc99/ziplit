use super::{Member, NamedTempFile, OpenArchive, balance, check_cancel, parents};
use anyhow::Result;
use rayon::prelude::*;
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::Instant,
};

pub(super) const MAX_SIZE: u64 = 256 * 1024;
pub(super) type Entry = (usize, PathBuf, Member);

pub(super) fn eligible(entry: &Entry) -> bool {
    !entry.2.directory && entry.2.size <= MAX_SIZE
}

// ZIP 읽기와 CRC 검증은 같은 열린 파일에서 한다. 디스크에는 한 묶음만 동시에 쓴다.
pub(super) fn extract_batch(
    archive: &mut OpenArchive,
    root: &Path,
    entries: &[Entry],
    buffer: &mut [u8],
    cancel: &AtomicBool,
    budget: &mut balance::Budget,
) -> Result<u64> {
    let mut decoded = Vec::with_capacity(entries.len());
    for (index, path, item) in entries {
        let mut data = Vec::with_capacity(item.size as usize);
        archive.copy_member(*index, item.size, &mut data, buffer, cancel, |_| {})?;
        decoded.push((path, data));
    }
    let write = |(path, data): &(&PathBuf, Vec<u8>)| -> Result<()> {
        check_cancel(cancel)?;
        let parent = parents(root, path.parent().unwrap_or(Path::new("")))?;
        let mut output = NamedTempFile::new_in(parent)?;
        output.write_all(data)?;
        check_cancel(cancel)?;
        output.persist_noclobber(root.join(path))?;
        Ok(())
    };
    let start = Instant::now();
    if decoded.len() > 1
        && let Some(pool) = balance::workers()
    {
        pool.install(|| decoded.par_iter().try_for_each(write))?;
    } else {
        decoded.iter().try_for_each(write)?;
    }
    budget.observe(start.elapsed());
    Ok(decoded.iter().map(|(_, data)| data.len() as u64).sum())
}
