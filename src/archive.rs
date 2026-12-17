use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail, ensure};
use encoding_rs::EUC_KR;
use icu_normalizer::ComposingNormalizer;
use tempfile::{NamedTempFile, TempPath};
use unarc_rs::unified::{ArchiveEntry, ArchiveEntryKind};
use zip::read::ZipFileEntry;

use crate::formats::{ArchiveSet, OtherArchive};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

type Reader = ZipArchive<BufReader<File>>;
mod korean;
pub mod mac_metadata;
#[cfg(test)]
mod mac_metadata_tests;
pub(crate) use korean::egg_first_volume;
mod balance;
pub use balance::Performance;
mod build;
pub mod edit;
mod fast_zip;
mod links;
#[cfg(test)]
mod locked_tests;
mod merge;
mod preview;
mod small_files;
mod verify;
pub use build::{BuildOptions, build_archives, convert};
pub use merge::{Conflict, extract_into};
pub use preview::{PreviewFile, PreviewKind, external_allowed, preview_kind};
pub use verify::verify_archive;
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
    pub skipped: usize,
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
    pub revision: String,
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
        Self::read_with_password(path, None)
    }

    pub fn read_with_password(path: &Path, password: Option<&str>) -> Result<Self> {
        Self::read_for_view(path, password, mac_metadata::included())
    }

    fn read_for_view(path: &Path, password: Option<&str>, include_mac: bool) -> Result<Self> {
        let revision = edit::revision(path)?;
        let set = ArchiveSet::identify(path)?;
        let archive = OpenArchive::read_with_password(&set, password)?;
        let members = archive.members()?;
        let mut folders = BTreeMap::<String, Vec<Item>>::new();
        let mut seen_dirs = HashSet::new();
        for (ordinal, member) in members.iter().enumerate() {
            if !include_mac && mac_metadata::hidden(&member.name, member.directory) {
                continue;
            }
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
        ensure!(
            edit::revision(path)? == revision,
            "압축 파일이 바뀌었어요. 새로 고침해 주세요."
        );
        Ok(Self {
            revision,
            folders,
            members,
            set,
            zip,
            previews: Default::default(),
        })
    }

    pub fn descendants<'a>(&'a self, folder: &'a str) -> impl Iterator<Item = &'a Item> + 'a {
        let prefix = format!("{folder}/");
        self.folders
            .iter()
            .filter(move |(parent, _)| {
                folder.is_empty() || parent.as_str() == folder || parent.starts_with(&prefix)
            })
            .flat_map(|(_, items)| items)
    }
    pub fn editable(&self) -> bool {
        is_zip(&self.set.first)
            && self.set.plain_zip()
            && self.zip.as_ref().is_some_and(|z| {
                let z = z.lock().unwrap();
                z.offset() == 0 && !z.has_duplicate_names()
            })
    }
    pub fn comment(&self) -> Option<String> {
        self.zip.as_ref().map(|z| {
            let zip = z.lock().unwrap();
            let raw = zip.comment();
            String::from_utf8(raw.to_vec()).unwrap_or_else(|_| EUC_KR.decode(raw).0.into_owned())
        })
    }
    pub fn counts(&self) -> (usize, usize, Option<u64>, bool) {
        let files = self.members.iter().filter(|m| !m.directory).count();
        let dirs = self
            .folders
            .values()
            .flatten()
            .filter(|i| i.directory)
            .count();
        let bytes = self
            .members
            .iter()
            .filter(|m| !m.directory)
            .try_fold(0u64, |n, m| n.checked_add(self.set.reported_size(m.size)?));
        (files, dirs, bytes, self.members.iter().any(|m| m.encrypted))
    }
    pub fn format_label(&self) -> String {
        use crate::format_name::Format;
        match self.set.kind {
            Format::SevenZip => "7Z".into(),
            Format::Lha => "LHA/LZH".into(),
            other => format!("{other:?}").to_uppercase(),
        }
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
    fn read_with_password(set: &ArchiveSet, password: Option<&str>) -> Result<Self> {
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
        let header_error = |e| {
            if set.supports_password() {
                decode_error(e, password.is_some(), false)
            } else {
                e
            }
        };
        let mut archive = set.open(password).map_err(header_error)?;
        let entries = archive.entries().map_err(header_error)?;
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
            Self::Zip(archive) => copy_zip(
                archive.by_index(index)?,
                expected,
                output,
                buffer,
                cancel,
                update,
            ),
            Self::Spanned(_) => unreachable!("분할 ZIP은 한 번에 읽는다."),
            Self::Other(archive, entries) => {
                check_cancel(cancel)?;
                let entry = &entries[index];
                let bytes = archive.read(index, entry).map_err(|e| {
                    if entry.is_encrypted() {
                        decode_error(e, true, true)
                    } else {
                        e
                    }
                })?;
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

pub fn normalized_leaf(name: &std::ffi::OsStr) -> std::ffi::OsString {
    name.to_str().map_or_else(
        || name.to_owned(),
        |s| ComposingNormalizer::new_nfc().normalize(s).as_ref().into(),
    )
}

fn normalize(name: &str) -> String {
    let path = name.replace('\\', "/");
    ComposingNormalizer::new_nfc()
        .normalize(path.trim_end_matches('/'))
        .into_owned()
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

fn copy_zip(
    file: impl Read,
    expected: u64,
    output: &mut impl Write,
    buffer: &mut [u8],
    cancel: &AtomicBool,
    update: impl FnMut(u64),
) -> Result<u64> {
    let written = copy(
        &mut file.take(expected.saturating_add(1)),
        output,
        buffer,
        cancel,
        update,
    )?;
    ensure!(
        written == expected,
        "ZIP의 원본 크기 정보와 실제 데이터가 달라요."
    );
    Ok(written)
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
        None,
        notify,
    )
}

#[derive(Debug)]
pub struct PasswordRequired;
impl std::fmt::Display for PasswordRequired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("압축 파일 암호가 필요해요.")
    }
}
impl std::error::Error for PasswordRequired {}

#[derive(Debug)]
struct InvalidPassword;
impl std::fmt::Display for InvalidPassword {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("암호가 맞지 않거나 압축 파일이 손상됐어요.")
    }
}
impl std::error::Error for InvalidPassword {}

pub fn invalid_password(e: &anyhow::Error) -> bool {
    e.is::<InvalidPassword>()
        || matches!(
            e.downcast_ref::<zip::result::ZipError>(),
            Some(zip::result::ZipError::InvalidPassword)
        )
}

// unarc-rs는 7Z 헤더 오류를 문자열로, 암호화된 본문 오류를 디코더 오류로 전달해요.
fn decode_error(e: anyhow::Error, supplied: bool, payload: bool) -> anyhow::Error {
    use unarc_rs::ArchiveError::*;
    match e.downcast_ref::<unarc_rs::ArchiveError>() {
        Some(EncryptionRequired { .. } | PasswordRequired { .. }) if !supplied => {
            e.context(self::PasswordRequired)
        }
        Some(ExternalLibrary { library, message })
            if library == "sevenz-rust2" && message == "PasswordRequired" && !supplied =>
        {
            e.context(self::PasswordRequired)
        }
        Some(InvalidPassword { .. }) => e.context(self::InvalidPassword),
        Some(ExternalLibrary { library, message })
            if supplied
                && library == "sevenz-rust2"
                && (message.starts_with("MaybeBadPassword(")
                    || message == "ChecksumVerificationFailed") =>
        {
            e.context(self::InvalidPassword)
        }
        Some(InvalidHeader { format }) if supplied && !payload && format == "RAR" => {
            e.context(self::InvalidPassword)
        }
        Some(DecompressionFailed { .. } | CrcMismatch { .. } | CorruptedEntry { .. })
            if payload =>
        {
            e.context(self::InvalidPassword)
        }
        Some(Io(err))
            if payload
                && matches!(
                    err.kind(),
                    io::ErrorKind::InvalidInput
                        | io::ErrorKind::InvalidData
                        | io::ErrorKind::UnexpectedEof
                ) =>
        {
            e.context(self::InvalidPassword)
        }
        _ => e,
    }
}

pub fn extract_configured(
    archive: &Path,
    selected: &[String],
    destination: Destination<'_>,
    cancel: &AtomicBool,
    policy: Performance,
    password: Option<&str>,
    notify: impl FnMut(usize, u64, u8),
) -> Result<Summary> {
    extract_members(
        archive,
        selected,
        destination,
        cancel,
        policy,
        password,
        mac_metadata::included(),
        None,
        notify,
    )
}

fn extract_members(
    archive: &Path,
    selected: &[String],
    destination: Destination<'_>,
    cancel: &AtomicBool,
    policy: Performance,
    password: Option<&str>,
    include_mac: bool,
    deferred: Option<&mut links::Plan>,
    mut notify: impl FnMut(usize, u64, u8),
) -> Result<Summary> {
    notify(0, 0, 0);
    let set = ArchiveSet::identify(archive)?;
    let mut archive = OpenArchive::read_with_password(&set, password)?;
    let selected: HashSet<&str> = selected.iter().map(String::as_str).collect();
    let mut planned = Vec::new();
    let mut roots = HashSet::new();
    let mut paths = BTreeMap::<String, bool>::new();
    for (index, member) in archive.members()?.into_iter().enumerate() {
        check_cancel(cancel)?;
        let visible = &member.name;
        if !include_mac && mac_metadata::hidden(visible, member.directory) {
            continue;
        }
        if !selected.is_empty()
            && !selected.contains(visible.as_str())
            && !visible
                .match_indices('/')
                .any(|(position, _)| selected.contains(&visible[..position]))
        {
            continue;
        }
        ensure!(
            member.regular || (matches!(archive, OpenArchive::Zip(_)) && !member.directory),
            "링크나 특수 파일은 풀 수 없어요. {visible}"
        );
        ensure!(
            !member.encrypted
                || ((set.plain_zip() || set.supports_password())
                    && matches!(destination, Destination::Named(_) | Destination::Smart)),
            "이 형식의 암호 파일은 풀 수 없어요."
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
    let encrypted = planned.iter().any(|(_, _, m)| m.encrypted && !m.directory);
    if encrypted && password.is_none() {
        return Err(PasswordRequired.into());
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
    // 암호 오류나 인증 실패 시 부분 추출된 파일까지 함께 정리해요.
    let staging = encrypted.then(|| tempfile::tempdir_in(&base)).transpose()?;
    let root = if let Some(dir) = &staging {
        dir.path().to_path_buf()
    } else if use_folder {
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
        base.clone()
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
            skipped: 0,
            path: root,
            count,
            bytes,
        });
    }
    let mut buf = vec![0; BUFFER];
    let mut count = 0;
    let mut bytes = 0;
    let mut links = links::Plan::default();
    if planned.iter().any(|(_, _, m)| !m.regular) {
        for (index, path, m) in &planned {
            check_cancel(cancel)?;
            if m.regular {
                links.record(path, m.directory);
            } else {
                let mut data = Vec::new();
                if (1..=4096).contains(&m.size) {
                    archive.copy_member(*index, m.size, &mut data, &mut buf, cancel, |_| {})?;
                }
                links.add(path.clone(), data);
            }
        }
        planned.retain(|(_, _, m)| m.regular);
    }
    let batch_small = !encrypted
        && matches!(archive, OpenArchive::Zip(_))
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
            let written = if member.encrypted && set.plain_zip() {
                let OpenArchive::Zip(reader) = &mut archive else {
                    unreachable!()
                };
                let file =
                    reader.by_index_decrypt(index, password.unwrap_or_default().as_bytes())?;
                copy_zip(
                    file,
                    member.size,
                    &mut output,
                    &mut buf,
                    cancel,
                    &mut update,
                )?
            } else if large {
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
    let skipped = if let Some(plan) = deferred {
        *plan = links;
        0
    } else {
        let (made, skipped) = links.restore(&root, cancel, &HashSet::new())?;
        count += made;
        skipped
    };
    drop(progress);
    check_cancel(cancel)?;
    let root = if let Some(dir) = staging {
        // 인증이 끝난 뒤에만 원본 옆으로 옮겨요. 단일 파일은 기존 파일을 덮지 않아요.
        if matches!(destination, Destination::Smart)
            && !use_folder
            && single_directory.is_none()
            && skipped == 0
        {
            let name = single.context("파일 이름이 비어 있어요.")?;
            TempPath::try_from_path(dir.path().join(name))?.persist_noclobber(base.join(name))?;
            notify(count, bytes, 100);
            return Ok(Summary {
                skipped: 0,
                path: base,
                count,
                bytes,
            });
        }
        let nested = single_directory.filter(|_| matches!(destination, Destination::Smart));
        let source = nested
            .map(|name| dir.path().join(name))
            .unwrap_or_else(|| dir.path().to_owned());
        let stem = if let Some(name) = nested {
            name.to_str().context("파일 이름이 비어 있어요.")?
        } else if checked_relative(set.stem()).is_ok() {
            set.stem()
        } else {
            "Archive"
        };
        let mut number = 1u64;
        loop {
            check_cancel(cancel)?;
            let dest = base.join(if number == 1 {
                stem.to_owned()
            } else {
                format!("{stem} ({number})")
            });
            if !dest.try_exists()? {
                match fs::rename(&source, &dest) {
                    Ok(()) => {
                        if nested.is_none() {
                            let _ = dir.keep();
                        }
                        break dest;
                    }
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
                    Err(e) => return Err(e.into()),
                }
            }
            number += 1;
        }
    } else {
        root
    };
    notify(count, bytes, 100);
    Ok(Summary {
        skipped,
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
    let name = ComposingNormalizer::new_nfc().normalize(&name).into_owned();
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
    create_with_options(target, sources, method, cancel, policy, None, notify)
}

pub fn create_with_options(
    target: &Path,
    sources: &[PathBuf],
    method: Method,
    cancel: &AtomicBool,
    policy: Performance,
    password: Option<&str>,
    notify: impl FnMut(usize, u64, u8),
) -> Result<Summary> {
    ZipCreation {
        method,
        policy,
        password,
        verify_after: false,
    }
    .create(target, sources, cancel, notify)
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
    let mut name = normalized_leaf(name.context("압축 파일 이름을 정할 수 없어요.")?);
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
        cancel,
        notify,
        true,
        ZipCreation {
            method: Method::Fast,
            policy: Performance::default(),
            password: None,
            verify_after: false,
        },
    )
}

pub struct ZipCreation<'a> {
    pub method: Method,
    pub policy: Performance,
    pub password: Option<&'a str>,
    pub verify_after: bool,
}

impl ZipCreation<'_> {
    pub fn create(
        self,
        target: &Path,
        sources: &[PathBuf],
        cancel: &AtomicBool,
        notify: impl FnMut(usize, u64, u8),
    ) -> Result<Summary> {
        create_zip(target, sources, cancel, notify, false, self)
    }
}

fn create_zip(
    target: &Path,
    sources: &[PathBuf],
    cancel: &AtomicBool,
    mut notify: impl FnMut(usize, u64, u8),
    number_collisions: bool,
    options: ZipCreation<'_>,
) -> Result<Summary> {
    let ZipCreation {
        method,
        policy,
        password,
        verify_after,
    } = options;
    ensure!(password != Some(""), "암호를 입력해 주세요.");
    notify(0, 0, 0);
    ensure!(
        is_zip(target),
        "저장할 파일의 확장자를 .zip으로 지정해 주세요."
    );
    ensure!(!sources.is_empty(), "압축할 파일이나 폴더를 선택해 주세요.");
    if !number_collisions {
        ensure!(!target.exists(), "같은 이름의 ZIP이 이미 있어요.");
    }
    let inputs = gather_inputs(sources, cancel)?;

    let parent = target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    ensure!(
        password.is_none() || inputs.iter().any(|i| !i.directory),
        "암호를 설정하려면 파일을 하나 이상 추가해 주세요."
    );
    let balanced =
        password.is_none() && matches!(method, Method::Fast) && fast_zip::applies(&inputs);
    let output = if balanced {
        large_output(parent)?
    } else {
        NamedTempFile::new_in(parent)?
    };
    let (file, temp): (File, TempPath) = output.into_parts();
    let mut writing = |n, b, p| notify(n, b, if verify_after { p / 2 } else { p });
    let mut progress = percent_callback(
        inputs.iter().filter(|i| !i.directory).map(|i| i.bytes),
        &mut writing,
    );
    let (count, bytes) = if balanced {
        fast_zip::write(file, &inputs, cancel, policy, &mut progress)?
    } else {
        write_standard(file, inputs, method, 1, password, cancel, &mut progress)?
    };
    check_cancel(cancel)?;
    drop(progress);
    if verify_after {
        notify(0, 0, 50);
        check_cancel(cancel)?;
        let mut archive = OpenArchive::Zip(open(&temp)?);
        let (checked_files, checked_bytes) =
            verify::verify_contents(&mut archive, true, password, cancel, |n, b, p| {
                notify(n, b, 50 + p / 2)
            })?;
        ensure!(
            checked_files == count && checked_bytes == bytes,
            "생성한 ZIP의 항목 수 또는 크기가 달라요."
        );
    }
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
    notify(count, bytes, 100);
    Ok(Summary {
        skipped: 0,
        path,
        count,
        bytes,
    })
}

fn gather_inputs(sources: &[PathBuf], cancel: &AtomicBool) -> Result<Vec<Input>> {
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

    Ok(inputs)
}

fn write_standard(
    file: File,
    inputs: Vec<Input>,
    method: Method,
    level: i64,
    password: Option<&str>,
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
            Method::Fast => (CompressionMethod::Deflated, Some(level)),
            Method::Stored => (CompressionMethod::Stored, None),
        };
        let options = SimpleFileOptions::default()
            .compression_method(compression)
            .compression_level(level)
            .large_file(input.bytes >= u32::MAX as u64 - BUFFER as u64);
        let options = match password {
            Some(pass) => options.with_aes_encryption(zip::AesMode::Aes256, pass),
            None => options,
        };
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

#[cfg(test)]
#[test]
fn password_zip_retry_and_selection() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("locked.zip");
    let out = tmp.path().join("out");
    fs::create_dir(&out)?;
    let mut writer = ZipWriter::new(File::create(&path)?);
    writer.start_file("public.txt", SimpleFileOptions::default())?;
    writer.write_all(b"public")?;
    writer.start_file(
        "secret.txt",
        SimpleFileOptions::default().with_aes_encryption(zip::AesMode::Aes256, " 암호 "),
    )?;
    writer.write_all(b"private")?;
    writer.finish()?;
    let run = |selected: &[String], pass: Option<&str>| {
        extract_configured(
            &path,
            selected,
            Destination::Named(&out),
            &AtomicBool::new(false),
            Performance::default(),
            pass,
            |_, _, _| {},
        )
    };
    assert!(run(&[], None).err().unwrap().is::<PasswordRequired>());
    assert!(matches!(
        run(&[], Some("wrong"))
            .err()
            .unwrap()
            .downcast_ref::<zip::result::ZipError>(),
        Some(zip::result::ZipError::InvalidPassword)
    ));
    assert_eq!(out.read_dir()?.count(), 0);
    let plain = run(&["public.txt".into()], None)?;
    assert_eq!(plain.count, 1);
    let result = run(&[], Some(" 암호 "))?;
    assert_ne!(plain.path, result.path);
    assert_eq!(fs::read(result.path.join("secret.txt"))?, b"private");
    assert!(!plain.path.join("secret.txt").exists());

    let cancel = AtomicBool::new(false);
    assert!(
        extract_configured(
            &path,
            &[],
            Destination::Named(&out),
            &cancel,
            Performance::default(),
            Some(" 암호 "),
            |files, _, _| {
                if files > 0 {
                    cancel.store(true, Ordering::Relaxed);
                }
            }
        )
        .is_err()
    );
    assert_eq!(out.read_dir()?.count(), 2);

    // 마지막 항목의 인증 코드만 훼손해도 결과 폴더가 남으면 안 돼요.
    let mut data = fs::read(&path)?;
    let central = data.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
    data[central - 1] ^= 1;
    fs::write(&path, data)?;
    assert!(run(&[], Some(" 암호 ")).is_err());
    assert_eq!(out.read_dir()?.count(), 2);

    use zip::unstable::write::FileOptionsExt;
    let mut writer = ZipWriter::new(File::create(&path)?);
    writer.start_file(
        "old.txt",
        SimpleFileOptions::default().with_deprecated_encryption(b"legacy")?,
    )?;
    writer.write_all(b"legacy text")?;
    writer.finish()?;
    let legacy = run(&["old.txt".into()], Some("legacy"))?;
    assert_eq!(fs::read(legacy.path.join("old.txt"))?, b"legacy text");
    Ok(())
}
