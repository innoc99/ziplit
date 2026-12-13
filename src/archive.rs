use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail, ensure};
use encoding_rs::EUC_KR;
use tempfile::{NamedTempFile, TempPath};
use unarc_rs::unified::{ArchiveEntry, ArchiveEntryKind};
use zip::read::ZipFileEntry;

use crate::formats::{ArchiveSet, OtherArchive};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

type Reader = ZipArchive<BufReader<File>>;
mod korean;
pub(crate) use korean::egg_first_volume;
mod balance;
pub use balance::Performance;
mod fast_zip;
mod preview;
mod small_files;
pub use preview::{PreviewFile, PreviewKind, external_allowed, preview_kind};
const BUFFER: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Destination<'a> {
    Smart,
    Directory(&'a Path),
    Named(&'a Path),
}

#[derive(Debug, Clone, Copy)]
pub enum Method {
    Fast,
    Stored,
}

#[derive(Debug)]
pub struct Summary {
    pub path: PathBuf,
    pub count: usize,
    pub bytes: u64,
}

pub fn is_zip(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
}

fn open(path: &Path) -> Result<Reader> {
    ZipArchive::new(BufReader::with_capacity(BUFFER, File::open(path)?))
        .context("ZIP 목록을 읽을 수 없어요.")
}

pub struct Index {
    folders: BTreeMap<String, Vec<Item>>,
    members: Vec<Member>,
    set: ArchiveSet,
    zip: Option<std::sync::Mutex<Reader>>,
    previews: std::sync::Mutex<preview::Cache>,
}

#[derive(Debug, Clone, Copy)]
pub enum Modified {
    System(std::time::SystemTime),
    Local {
        year: u16,
        month: u8,
        day: u8,
        hour: u8,
        minute: u8,
    },
}

#[derive(Debug)]
pub struct Item {
    pub ordinal: Option<usize>,
    pub path: String,
    pub name: String,
    pub directory: bool,
    pub size: Option<u64>,
    pub packed: Option<u64>,
    pub modified: Option<Modified>,
}

impl Index {
    pub fn read(path: &Path) -> Result<Self> {
        let set = ArchiveSet::identify(path)?;
        let archive = OpenArchive::read(&set)?;
        let members = archive.members()?;
        let mut folders = BTreeMap::<String, Vec<Item>>::new();
        let mut seen_dirs = HashSet::new();
        for (ordinal, member) in members.iter().enumerate() {
            let mut parts = member.name.split('/').peekable();
            let mut parent = String::new();
            while let Some(part) = parts.next() {
                let is_dir = member.directory || parts.peek().is_some();
                let path = if parent.is_empty() {
                    part.to_owned()
                } else {
                    format!("{parent}/{part}")
                };
                if !is_dir || seen_dirs.insert(path.clone()) {
                    folders.entry(parent).or_default().push(Item {
                        ordinal: (!is_dir).then_some(ordinal),
                        path: path.clone(),
                        name: part.to_owned(),
                        directory: is_dir,
                        size: if is_dir {
                            None
                        } else {
                            set.reported_size(member.size)
                        },
                        packed: (!is_dir).then_some(member.packed),
                        modified: parts.peek().is_none().then_some(member.modified).flatten(),
                    });
                }
                parent = path;
            }
        }
        for list in folders.values_mut() {
            list.sort_unstable_by(|left, right| {
                right
                    .directory
                    .cmp(&left.directory)
                    .then_with(|| left.name.cmp(&right.name))
            });
        }
        let zip = match archive {
            OpenArchive::Zip(reader) => Some(std::sync::Mutex::new(reader)),
            _ => None,
        };
        Ok(Self {
            folders,
            members,
            set,
            zip,
            previews: Default::default(),
        })
    }

    pub fn children(&self, folder: &str) -> &[Item] {
        self.folders.get(folder).map_or(&[], Vec::as_slice)
    }
}

#[derive(Debug, Clone)]
struct Member {
    name: String,
    size: u64,
    packed: u64,
    modified: Option<Modified>,
    directory: bool,
    regular: bool,
    encrypted: bool,
}

enum OpenArchive {
    Korean(korean::Decoder),
    Zip(Reader),
    Spanned(rarchive::Archive),
    Other(OtherArchive, Vec<ArchiveEntry>),
}

impl OpenArchive {
    fn read(set: &ArchiveSet) -> Result<Self> {
        if matches!(
            set.kind,
            crate::format_name::Format::Alz | crate::format_name::Format::Egg
        ) {
            return Ok(Self::Korean(korean::Decoder::open(set)?));
        }
        if set.plain_zip() {
            return Ok(Self::Zip(open(&set.first)?));
        }
        if let Some(path) = set.spanned_zip() {
            return Ok(Self::Spanned(rarchive::Archive::open(path)?));
        }
        let mut archive = set.open()?;
        let entries = archive.entries()?;
        Ok(Self::Other(archive, entries))
    }

    fn members(&self) -> Result<Vec<Member>> {
        match self {
            Self::Korean(decoder) => Ok(decoder.members().to_vec()),
            Self::Zip(archive) => {
                let metadata = archive.metadata();
                (0..archive.len())
                    .map(|index| {
                        let entry = metadata.entry(index)?;
                        Ok(Member {
                            name: normalize(&zip_entry_name(&entry)?),
                            size: entry.size(),
                            packed: entry.compressed_size(),
                            modified: entry.last_modified().map(|date| Modified::Local {
                                year: date.year(),
                                month: date.month(),
                                day: date.day(),
                                hour: date.hour(),
                                minute: date.minute(),
                            }),
                            directory: entry.is_dir(),
                            regular: !entry.is_symlink(),
                            encrypted: entry.encrypted(),
                        })
                    })
                    .collect()
            }
            Self::Spanned(archive) => Ok(archive
                .entries()
                .iter()
                .map(|entry| Member {
                    name: normalize(&decode_zip_name(&entry.raw_name, &entry.name)),
                    size: entry.size,
                    packed: entry.packed_size,
                    modified: entry.mtime.map(Modified::System),
                    directory: entry.is_dir,
                    regular: !entry.is_link,
                    encrypted: entry.encrypted,
                })
                .collect()),
            Self::Other(_, entries) => Ok(entries
                .iter()
                .map(|entry| Member {
                    name: normalize(entry.name()),
                    size: entry.original_size(),
                    packed: entry.compressed_size(),
                    modified: entry
                        .modified_time()
                        .filter(|d| d.month() > 0 && d.day() > 0)
                        .map(|date| Modified::Local {
                            year: date.year(),
                            month: date.month(),
                            day: date.day(),
                            hour: date.hour(),
                            minute: date.minute(),
                        }),
                    directory: entry.is_directory(),
                    regular: matches!(
                        entry.kind(),
                        ArchiveEntryKind::File | ArchiveEntryKind::Directory
                    ),
                    encrypted: entry.is_encrypted(),
                })
                .collect()),
        }
    }

    fn copy_member(
        &mut self,
        index: usize,
        expected: u64,
        output: &mut impl Write,
        buffer: &mut [u8],
        cancel: &AtomicBool,
        update: impl FnMut(u64),
    ) -> Result<u64> {
        match self {
            Self::Korean(decoder) => decoder.copy_member(index, output, buffer, cancel, update),
            Self::Zip(archive) => {
                let mut file = archive.by_index(index)?.take(expected.saturating_add(1));
                let written = copy(&mut file, output, buffer, cancel, update)?;
                ensure!(
                    written == expected,
                    "ZIP의 원본 크기 정보와 실제 데이터가 달라요."
                );
                Ok(written)
            }
            Self::Spanned(_) => unreachable!("분할 ZIP은 한 번에 읽는다."),
            Self::Other(archive, entries) => {
                check_cancel(cancel)?;
                let bytes = archive.read(index, &entries[index])?;
                check_cancel(cancel)?;
                ensure!(
                    bytes.len() as u64 == expected || expected == 0,
                    "압축 파일의 기록과 실제 크기가 달라요."
                );
                copy(&mut &bytes[..], output, buffer, cancel, update)
            }
        }
    }
}

fn normalize(name: &str) -> String {
    name.replace('\\', "/").trim_end_matches('/').to_owned()
}

fn zip_entry_name(entry: &ZipFileEntry<'_>) -> Result<String> {
    Ok(decode_zip_name(entry.name_raw(), &entry.name()?))
}

fn decode_zip_name(raw: &[u8], decoded: &str) -> String {
    if raw.is_ascii() || decoded.chars().any(is_hangul) {
        return decoded.to_owned();
    }
    if let Ok(utf8) = std::str::from_utf8(raw) {
        return utf8.to_owned();
    }
    let (korean, malformed) = EUC_KR.decode_without_bom_handling(raw);
    if !malformed && korean.chars().any(is_hangul) {
        korean.into_owned()
    } else {
        decoded.to_owned()
    }
}

fn is_hangul(ch: char) -> bool {
    ('가'..='힣').contains(&ch)
}

fn is_reparse(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    meta.file_type().is_symlink()
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    ensure!(!cancel.load(Ordering::Relaxed), "작업을 취소했어요.");
    Ok(())
}

fn checked_relative(name: &str) -> Result<PathBuf> {
    let mut result = PathBuf::new();
    for part in name.trim_end_matches(['/', '\\']).split(['/', '\\']) {
        let device = part
            .split('.')
            .next()
            .unwrap_or_default()
            .trim_end()
            .to_ascii_uppercase();
        let numbered_device = device
            .strip_prefix("COM")
            .or_else(|| device.strip_prefix("LPT"))
            .is_some_and(|suffix| {
                matches!(
                    suffix,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            });
        ensure!(
            !part.is_empty()
                && !part.ends_with([' ', '.'])
                && !part
                    .chars()
                    .any(|ch| ch.is_control() || ":<>|\"?*".contains(ch))
                && !matches!(
                    device.as_str(),
                    "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
                )
                && !numbered_device,
            "Windows에 안전하게 저장할 수 없는 ZIP 경로예요. {name}"
        );
        result.push(part);
    }
    Ok(result)
}

fn parents(root: &Path, relative: &Path) -> Result<PathBuf> {
    let mut path = root.to_path_buf();
    for part in relative {
        path.push(part);
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(error) if error.kind() == io::ErrorKind::NotFound => match fs::create_dir(&path) {
                Ok(()) => continue,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    fs::symlink_metadata(&path)?
                }
                Err(error) => return Err(error.into()),
            },
            Err(error) => return Err(error.into()),
        };
        ensure!(
            meta.is_dir() && !is_reparse(&meta),
            "폴더 경로가 다른 파일과 겹쳐요. {}",
            path.display()
        );
    }
    Ok(path)
}

fn copy(
    reader: &mut impl Read,
    writer: &mut impl Write,
    buffer: &mut [u8],
    cancel: &AtomicBool,
    mut update: impl FnMut(u64),
) -> Result<u64> {
    let mut bytes = 0;
    loop {
        check_cancel(cancel)?;
        let read = match reader.read(buffer) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if read == 0 {
            return Ok(bytes);
        }
        writer.write_all(&buffer[..read])?;
        bytes += read as u64;
        update(bytes);
    }
}

fn large_output(parent: &Path) -> io::Result<NamedTempFile> {
    tempfile::Builder::new().make_in(parent, |path| {
        let mut opts = fs::OpenOptions::new();
        opts.create_new(true).write(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::{
                FILE_FLAG_SEQUENTIAL_SCAN, FILE_FLAG_WRITE_THROUGH,
            };
            opts.custom_flags(FILE_FLAG_SEQUENTIAL_SCAN | FILE_FLAG_WRITE_THROUGH);
        }
        opts.open(path)
    })
}

fn validate_output(root: &Path, relative: &Path, directory: bool) -> Result<()> {
    let mut path = root.to_path_buf();
    let mut components = relative.iter().peekable();
    while let Some(component) = components.next() {
        path.push(component);
        match fs::symlink_metadata(&path) {
            Ok(meta) => ensure!(
                (components.peek().is_some() || directory) && meta.is_dir() && !is_reparse(&meta),
                "대상에 같은 이름이 있어요. {}",
                path.display()
            ),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn reserve_directory(
    base: &Path,
    stem: &std::ffi::OsStr,
    mut number: u64,
    cancel: &AtomicBool,
) -> Result<PathBuf> {
    loop {
        check_cancel(cancel)?;
        let mut name = stem.to_os_string();
        if number > 1 {
            name.push(format!(" ({number})"));
        }
        let path = base.join(name);
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => number += 1,
            Err(error) => return Err(error).context("압축을 풀 폴더를 만들 수 없어요."),
        }
    }
}

// 복사 중에는 99%까지 표시하고, 최종 파일 저장이 성공한 뒤에만 100%를 보낸다.
fn percent_callback<'a>(
    sizes: impl Iterator<Item = u64>,
    notify: &'a mut impl FnMut(usize, u64, u8),
) -> impl FnMut(usize, u64) + 'a {
    let (files, total) = sizes.fold((0u128, 0u128), |(n, sum), size| {
        (n + 1, sum + u128::from(size))
    });
    move |count, bytes| {
        let (done, units) = if total > 0 {
            (u128::from(bytes), total)
        } else {
            (count as u128, files.max(1))
        };
        notify(count, bytes, (done * 100 / units).min(99) as u8);
    }
}

pub fn extract(
    archive: &Path,
    selected: &[String],
    destination: Destination<'_>,
    cancel: &AtomicBool,
    mut progress: impl FnMut(usize, u64),
) -> Result<Summary> {
    extract_with_progress(archive, selected, destination, cancel, |files, bytes, _| {
        progress(files, bytes)
    })
}

pub fn extract_with_progress(
    archive: &Path,
    selected: &[String],
    destination: Destination<'_>,
    cancel: &AtomicBool,
    notify: impl FnMut(usize, u64, u8),
) -> Result<Summary> {
    extract_configured(
        archive,
        selected,
        destination,
        cancel,
        Performance::default(),
        notify,
    )
}

pub fn extract_configured(
    archive: &Path,
    selected: &[String],
    destination: Destination<'_>,
    cancel: &AtomicBool,
    policy: Performance,
    mut notify: impl FnMut(usize, u64, u8),
) -> Result<Summary> {
    notify(0, 0, 0);
    let set = ArchiveSet::identify(archive)?;
    let mut archive = OpenArchive::read(&set)?;
    let selected: HashSet<&str> = selected.iter().map(String::as_str).collect();
    let mut planned = Vec::new();
    let mut roots = HashSet::new();
    let mut paths = BTreeMap::<String, bool>::new();
    for (index, member) in archive.members()?.into_iter().enumerate() {
        check_cancel(cancel)?;
        let visible = &member.name;
        if !selected.is_empty()
            && !selected.contains(visible.as_str())
            && !visible
                .match_indices('/')
                .any(|(position, _)| selected.contains(&visible[..position]))
        {
            continue;
        }
        ensure!(member.regular, "링크나 특수 파일은 풀 수 없어요. {visible}");
        ensure!(
            !member.encrypted,
            "암호가 걸린 압축 파일은 첫 버전에서 풀 수 없어요."
        );
        let relative = checked_relative(visible)?;
        let folded = normalize(&relative.to_string_lossy()).to_lowercase();
        ensure!(
            paths.insert(folded, member.directory).is_none(),
            "같은 위치를 가리키는 항목이 있어요. {visible}"
        );
        roots.insert(relative.iter().next().expect("검사된 압축 경로").to_owned());
        planned.push((index, relative, member));
    }
    ensure!(!planned.is_empty(), "풀 수 있는 항목이 없어요.");
    for (_, path, _) in &planned {
        for parent in path.ancestors().skip(1) {
            let key = normalize(&parent.to_string_lossy()).to_lowercase();
            ensure!(
                paths.get(&key) != Some(&false),
                "파일과 폴더 경로가 겹쳐요. {}",
                path.display()
            );
        }
    }
    if let OpenArchive::Korean(decoder) = &mut archive {
        decoder.stage_solid(
            planned
                .iter()
                .filter(|(_, _, m)| !m.directory)
                .map(|(i, _, _)| *i),
            cancel,
        )?;
    }
    let base = match destination {
        Destination::Directory(path) | Destination::Named(path) => path,
        Destination::Smart => set.parent(),
    }
    .canonicalize()?;
    check_cancel(cancel)?;
    let single = roots.iter().next().filter(|_| roots.len() == 1);
    let collision = single.is_some_and(|name| {
        !matches!(fs::symlink_metadata(base.join(name)),
            Err(error) if error.kind() == io::ErrorKind::NotFound)
    });
    let single_directory = single.filter(|_| {
        planned
            .iter()
            .any(|(_, path, member)| member.directory || path.components().count() > 1)
    });
    let use_folder = match destination {
        Destination::Directory(_) => false,
        Destination::Named(_) => true,
        Destination::Smart => roots.len() != 1 || collision,
    };
    let root = if use_folder {
        if let (Destination::Smart, Some(name)) = (destination, single_directory) {
            let output = reserve_directory(&base, name, 2, cancel)?;
            planned.retain_mut(|(_, path, _)| {
                let relative = path.strip_prefix(name).expect("확인한 단일 최상위 폴더");
                if relative.as_os_str().is_empty() {
                    return false;
                }
                *path = relative.to_owned();
                true
            });
            output
        } else {
            let stem = if checked_relative(set.stem()).is_ok() {
                set.stem()
            } else {
                #[cfg(windows)]
                let fallback = crate::language::translate(&crate::language::current(), "압축 파일");
                #[cfg(not(windows))]
                let fallback = "Archive";
                if !fallback.contains(['/', '\\']) && checked_relative(fallback).is_ok() {
                    fallback
                } else {
                    "ZipLit"
                }
            };
            reserve_directory(&base, stem.as_ref(), 1, cancel)?
        }
    } else {
        for (_, name, member) in &planned {
            validate_output(&base, name, member.directory)?;
        }
        base
    };
    let mut progress = percent_callback(
        planned
            .iter()
            .filter(|(_, _, m)| !m.directory)
            .map(|(_, _, m)| m.size),
        &mut notify,
    );
    if let OpenArchive::Spanned(archive) = &archive {
        let mut sink = SpanSink {
            root: &root,
            members: planned
                .into_iter()
                .map(|(index, path, _)| (index, path))
                .collect(),
            cancel,
            progress,
            next_index: 0,
            current: None,
            count: 0,
            bytes: 0,
        };
        archive.extract(&mut sink).with_context(|| {
            format!(
                "분할 ZIP을 푸는 중 문제가 생겼어요. 완료한 파일 {}개",
                sink.count
            )
        })?;
        let (count, bytes) = (sink.count, sink.bytes);
        drop(sink);
        check_cancel(cancel)?;
        notify(count, bytes, 100);
        return Ok(Summary {
            path: root,
            count,
            bytes,
        });
    }
    let mut buf = vec![0; BUFFER];
    let mut count = 0;
    let mut bytes = 0;
    let batch_small = matches!(archive, OpenArchive::Zip(_))
        && planned
            .iter()
            .filter(|e| small_files::eligible(e))
            .take(64)
            .count()
            == 64;
    let mut budget = balance::Budget::new(if batch_small { 4 } else { 1 }, policy);
    let mut pending = planned.into_iter().peekable();
    while let Some(entry) = pending.next() {
        if batch_small && small_files::eligible(&entry) {
            let mut entries = vec![entry];
            while entries.len() < budget.width {
                let Some(next) = pending.next_if(small_files::eligible) else {
                    break;
                };
                entries.push(next);
            }
            bytes += small_files::extract_batch(
                &mut archive,
                &root,
                &entries,
                &mut buf,
                cancel,
                &mut budget,
            )
            .with_context(|| format!("작은 파일 묶음 풀기 실패 · 앞서 완료한 파일 {count}개"))?;
            count += entries.len();
            progress(count, bytes);
            continue;
        }
        let (index, name, member) = entry;
        check_cancel(cancel).with_context(|| format!("완료한 파일 {count}개"))?;
        let result = (|| -> Result<()> {
            if member.directory {
                parents(&root, &name)?;
                return Ok(());
            }
            let target = root.join(&name);
            let parent = parents(&root, name.parent().unwrap_or(Path::new("")))?;
            let large = member.size >= 16 * 1024 * 1024 && matches!(archive, OpenArchive::Zip(_));
            let mut output = if large {
                large_output(&parent)?
            } else {
                NamedTempFile::new_in(parent)?
            };
            let mut update = |partial| progress(count, bytes + partial);
            let written = if large {
                let mut writer = BufWriter::with_capacity(1024 * 1024, output.as_file_mut());
                let written = archive.copy_member(
                    index,
                    member.size,
                    &mut writer,
                    &mut buf,
                    cancel,
                    &mut update,
                )?;
                writer.flush()?;
                written
            } else {
                archive.copy_member(
                    index,
                    member.size,
                    &mut output,
                    &mut buf,
                    cancel,
                    &mut update,
                )?
            };
            ensure!(
                written == member.size || member.size == 0,
                "압축 파일의 기록과 실제 크기가 달라요."
            );
            check_cancel(cancel)?;
            output.persist_noclobber(target)?;
            bytes += written;
            count += 1;
            progress(count, bytes);
            Ok(())
        })();
        result.with_context(|| format!("{} 풀기 실패 · 완료한 파일 {count}개", name.display()))?;
    }
    drop(progress);
    check_cancel(cancel)?;
    notify(count, bytes, 100);
    Ok(Summary {
        path: root,
        count,
        bytes,
    })
}

struct SpanSink<'a, F> {
    root: &'a Path,
    members: BTreeMap<usize, PathBuf>,
    cancel: &'a AtomicBool,
    progress: F,
    next_index: usize,
    current: Option<(NamedTempFile, PathBuf, u64)>,
    count: usize,
    bytes: u64,
}

impl<F: FnMut(usize, u64)> rarchive::Sink for SpanSink<'_, F> {
    fn begin(&mut self, entry: &rarchive::Entry) -> io::Result<bool> {
        check_cancel(self.cancel).map_err(io::Error::other)?;
        let next = self.next_index;
        self.next_index += 1;
        let Some(relative) = self.members.get(&next) else {
            return Ok(false);
        };
        if entry.is_dir {
            parents(self.root, relative).map_err(io::Error::other)?;
            return Ok(false);
        }
        let folder = parents(self.root, relative.parent().unwrap_or(Path::new("")))
            .map_err(io::Error::other)?;
        self.current = Some((NamedTempFile::new_in(folder)?, self.root.join(relative), 0));
        Ok(true)
    }

    fn data(&mut self, bytes: &[u8]) -> io::Result<()> {
        check_cancel(self.cancel).map_err(io::Error::other)?;
        let Some((output, _, written)) = &mut self.current else {
            return Err(io::Error::other("분할 ZIP 출력이 열리지 않았어요."));
        };
        output.write_all(bytes)?;
        *written += bytes.len() as u64;
        (self.progress)(self.count, self.bytes + *written);
        Ok(())
    }

    fn end(&mut self, entry: &rarchive::Entry) -> io::Result<()> {
        if let Some((output, path, written)) = self.current.take() {
            check_cancel(self.cancel).map_err(io::Error::other)?;
            if written != entry.size {
                return Err(io::Error::other("분할 ZIP의 기록과 실제 크기가 달라요."));
            }
            output.persist_noclobber(path).map_err(io::Error::other)?;
            self.count += 1;
            self.bytes += written;
            (self.progress)(self.count, self.bytes);
        }
        Ok(())
    }
}

struct Input {
    path: PathBuf,
    name: String,
    bytes: u64,
    directory: bool,
}

fn gather(path: &Path, base: &Path, cancel: &AtomicBool, inputs: &mut Vec<Input>) -> Result<()> {
    check_cancel(cancel)?;
    let info = fs::symlink_metadata(path)?;
    ensure!(
        !is_reparse(&info),
        "링크나 연결 지점은 압축할 수 없어요. {}",
        path.display()
    );
    ensure!(
        info.is_file() || info.is_dir(),
        "일반 파일이나 폴더를 선택해 주세요."
    );
    let name = path
        .strip_prefix(base)?
        .to_str()
        .context("이름을 UTF-8로 저장할 수 없어요.")?
        .replace('\\', "/");
    checked_relative(&name)?;
    inputs.push(Input {
        path: path.to_owned(),
        name,
        bytes: info.len(),
        directory: info.is_dir(),
    });
    if info.is_dir() {
        for entry in fs::read_dir(path)? {
            gather(&entry?.path(), base, cancel, inputs)?;
        }
    }
    Ok(())
}

pub fn create(
    target: &Path,
    sources: &[PathBuf],
    method: Method,
    cancel: &AtomicBool,
    mut progress: impl FnMut(usize, u64),
) -> Result<Summary> {
    create_with_progress(target, sources, method, cancel, |files, bytes, _| {
        progress(files, bytes)
    })
}

pub fn create_with_progress(
    target: &Path,
    sources: &[PathBuf],
    method: Method,
    cancel: &AtomicBool,
    notify: impl FnMut(usize, u64, u8),
) -> Result<Summary> {
    create_configured(
        target,
        sources,
        method,
        cancel,
        Performance::default(),
        notify,
    )
}

pub fn create_configured(
    target: &Path,
    sources: &[PathBuf],
    method: Method,
    cancel: &AtomicBool,
    policy: Performance,
    notify: impl FnMut(usize, u64, u8),
) -> Result<Summary> {
    create_zip(target, sources, method, cancel, notify, false, policy)
}

pub fn create_beside(
    sources: &[PathBuf],
    cancel: &AtomicBool,
    notify: impl FnMut(usize, u64, u8),
) -> Result<Summary> {
    create_beside_with_suffix(sources, cancel, notify, |n| format!(" 외 {n}개"))
}

pub fn create_beside_with_suffix(
    sources: &[PathBuf],
    cancel: &AtomicBool,
    notify: impl FnMut(usize, u64, u8),
    suffix: impl FnOnce(usize) -> String,
) -> Result<Summary> {
    let first = sources
        .first()
        .context("압축할 파일이나 폴더를 선택해 주세요.")?;
    let parent = first
        .parent()
        .context("드라이브 전체는 압축할 수 없어요.")?;
    let name = if first.is_dir() {
        first.file_name()
    } else {
        first.file_stem()
    };
    let mut name = name.context("압축 파일 이름을 정할 수 없어요.")?.to_owned();
    if sources.len() > 1 {
        let extra = suffix(sources.len() - 1);
        ensure!(
            !extra.contains(['/', '\\', ':', '\0']),
            "압축 파일 이름을 정할 수 없어요."
        );
        name.push(extra);
    }
    name.push(".zip");
    create_zip(
        &parent.join(name),
        sources,
        Method::Fast,
        cancel,
        notify,
        true,
        Performance::default(),
    )
}

fn create_zip(
    target: &Path,
    sources: &[PathBuf],
    method: Method,
    cancel: &AtomicBool,
    mut notify: impl FnMut(usize, u64, u8),
    number_collisions: bool,
    policy: Performance,
) -> Result<Summary> {
    notify(0, 0, 0);
    ensure!(
        is_zip(target),
        "저장할 파일의 확장자를 .zip으로 지정해 주세요."
    );
    ensure!(!sources.is_empty(), "압축할 파일이나 폴더를 선택해 주세요.");
    if !number_collisions {
        ensure!(!target.exists(), "같은 이름의 ZIP이 이미 있어요.");
    }
    let mut inputs = Vec::new();
    for path in sources {
        let base = path.parent().context("드라이브 전체는 압축할 수 없어요.")?;
        gather(path, base, cancel, &mut inputs)?;
    }
    let mut seen = HashSet::new();
    for input in &inputs {
        if !seen.insert(input.name.to_lowercase()) {
            bail!("압축할 파일 이름이 겹쳐요. {}", input.name);
        }
    }

    let parent = target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let balanced = matches!(method, Method::Fast) && fast_zip::applies(&inputs);
    let output = if balanced {
        large_output(parent)?
    } else {
        NamedTempFile::new_in(parent)?
    };
    let (file, temp): (File, TempPath) = output.into_parts();
    let mut progress = percent_callback(
        inputs.iter().filter(|i| !i.directory).map(|i| i.bytes),
        &mut notify,
    );
    let (count, bytes) = if balanced {
        fast_zip::write(file, &inputs, cancel, policy, &mut progress)?
    } else {
        write_standard(file, inputs, method, cancel, &mut progress)?
    };
    check_cancel(cancel)?;
    let mut path = target.to_owned();
    let mut temp = temp;
    let mut number = 1u64;
    loop {
        check_cancel(cancel)?;
        match temp.persist_noclobber(&path) {
            Ok(()) => break,
            Err(err)
                if number_collisions
                    && (err.error.kind() == io::ErrorKind::AlreadyExists || path.is_dir()) =>
            {
                temp = err.path;
                number += 1;
                let mut name = target
                    .file_stem()
                    .context("ZIP 이름을 읽을 수 없어요.")?
                    .to_owned();
                name.push(format!(" ({number}).zip"));
                path.set_file_name(name);
            }
            Err(err) => return Err(err.into()),
        }
    }
    drop(progress);
    notify(count, bytes, 100);
    Ok(Summary { path, count, bytes })
}

fn write_standard(
    file: File,
    inputs: Vec<Input>,
    method: Method,
    cancel: &AtomicBool,
    mut progress: impl FnMut(usize, u64),
) -> Result<(usize, u64)> {
    let mut zip = ZipWriter::new(BufWriter::with_capacity(BUFFER, file));
    let mut buffer = vec![0; BUFFER];
    let mut bytes = 0;
    let mut count = 0;
    for input in inputs {
        check_cancel(cancel)?;
        if input.directory {
            zip.add_directory(input.name, SimpleFileOptions::default())?;
            continue;
        }
        let (compression, level) = match method {
            Method::Fast => (CompressionMethod::Deflated, Some(1)),
            Method::Stored => (CompressionMethod::Stored, None),
        };
        let options = SimpleFileOptions::default()
            .compression_method(compression)
            .compression_level(level)
            .large_file(input.bytes >= u32::MAX as u64 - BUFFER as u64);
        zip.start_file(&input.name, options)?;
        bytes += copy(
            &mut File::open(&input.path)?,
            &mut zip,
            &mut buffer,
            cancel,
            |partial| progress(count, bytes + partial),
        )?;
        count += 1;
        progress(count, bytes);
    }
    zip.finish()?.flush()?;
    Ok((count, bytes))
}
