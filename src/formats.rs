use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{BufReader, Read, Seek};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use unarc_rs::unified::{
    ArchiveEntry, ArchiveFormat, ArchiveOptions, UnifiedArchive, VolumeProvider,
};
use unarc_rs::zip::MultiVolumeReader;

use crate::format_name::{Format, format};

#[derive(Debug)]
pub struct ArchiveSet {
    pub first: PathBuf,
    parts: Vec<PathBuf>,
    pub(crate) kind: Format,
    stem: String,
}

#[derive(Debug, Clone, Copy)]
enum PartKind {
    Bytes(Format),
    ZipDisks,
    RarParts,
    RarDisks,
}

fn rar_part(name: &str) -> Option<(&str, usize)> {
    let (prefix, extension) = name.rsplit_once('.')?;
    if !extension.eq_ignore_ascii_case("rar") {
        return None;
    }
    let (base, part) = prefix.rsplit_once('.')?;
    let digits = part.get(4..)?;
    if !part.get(..4)?.eq_ignore_ascii_case("part")
        || !digits.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    Some((base, digits.parse().ok()?))
}

fn locate_parts(path: &Path, base: &str, kind: PartKind) -> Result<BTreeMap<usize, PathBuf>> {
    let mut parts = BTreeMap::<usize, PathBuf>::new();
    for file in fs::read_dir(parent(path))? {
        let file = file?;
        let name = file.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some((stem, ext)) = name.rsplit_once('.') else {
            continue;
        };
        let position = match kind {
            PartKind::RarParts => rar_part(name)
                .filter(|(prefix, _)| prefix.eq_ignore_ascii_case(base))
                .map(|(_, number)| number),
            _ if !stem.eq_ignore_ascii_case(base) => None,
            PartKind::Bytes(_) if ext.len() >= 3 => ext.parse().ok(),
            PartKind::ZipDisks if ext.len() >= 3 => {
                ext.strip_prefix(['z', 'Z']).and_then(|n| n.parse().ok())
            }
            PartKind::RarDisks if ext.len() == 3 => ext
                .strip_prefix(['r', 'R'])
                .and_then(|n| n.parse::<usize>().ok())
                .map(|n| n + 1),
            _ => None,
        };
        if let Some(position) = position {
            ensure!(
                parts.insert(position, file.path()).is_none(),
                "같은 번호의 분할 파일이 둘 이상 있어요. {position}"
            );
        }
    }
    Ok(parts)
}

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

impl ArchiveSet {
    pub fn identify(path: &Path) -> Result<Self> {
        let kind = format(path).context("지원하는 압축 파일을 선택해 주세요.")?;
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .context("파일 이름을 확인할 수 없어요.")?;
        let (base, ext) = name
            .rsplit_once('.')
            .context("파일 확장자를 확인할 수 없어요.")?;
        if matches!(kind, Format::Alz | Format::Egg) {
            let first = if kind == Format::Egg {
                crate::archive::egg_first_volume(path)?
            } else if let Some(part) = crate::format_name::alz_part_number(ext) {
                let first = path.with_extension("alz");
                ensure!(first.is_file(), "첫 번째 분할 파일이 없어요. {base}.alz");
                for n in 0..part - 1 {
                    let suffix = format!("{}{:02}", char::from(b'a' + (n / 100) as u8), n % 100);
                    ensure!(
                        path.with_extension(&suffix).is_file(),
                        "분할 파일이 없어요. {base}.{suffix}"
                    );
                }
                first
            } else {
                path.to_owned()
            };
            let stem = first
                .file_stem()
                .and_then(|s| s.to_str())
                .context("압축 이름을 읽을 수 없어요.")?;
            let stem = if kind == Format::Egg {
                stem.rsplit_once('.')
                    .filter(|(_, end)| {
                        end.to_ascii_lowercase()
                            .strip_prefix("vol")
                            .is_some_and(|n| n.parse::<usize>() == Ok(1))
                    })
                    .map_or(stem, |(base, _)| base)
            } else {
                stem
            };
            return Ok(Self {
                stem: icu_normalizer::ComposingNormalizer::new_nfc().normalize(stem).into_owned(),
                first,
                kind,
                parts: Vec::new(),
            });
        }
        let part_kind = if ext.len() >= 3 && ext.bytes().all(|byte| byte.is_ascii_digit()) {
            Some((base, PartKind::Bytes(kind)))
        } else if kind == Format::Zip
            && (ext.eq_ignore_ascii_case("zip") && path.with_extension("z01").is_file()
                || ext.len() >= 3 && ext.as_bytes()[1..].iter().all(u8::is_ascii_digit))
        {
            Some((base, PartKind::ZipDisks))
        } else if let Some((prefix, _)) = rar_part(name) {
            Some((prefix, PartKind::RarParts))
        } else if kind == Format::Rar
            && (ext.eq_ignore_ascii_case("rar") && path.with_extension("r00").is_file()
                || ext.len() == 3 && ext.as_bytes()[1..].iter().all(u8::is_ascii_digit))
        {
            Some((base, PartKind::RarDisks))
        } else {
            None
        };
        let Some((base, part_kind)) = part_kind else {
            let stem = if kind == Format::Tar && base.to_ascii_lowercase().ends_with(".tar") {
                &base[..base.len() - 4]
            } else {
                base
            };
            return Ok(Self {
                first: path.to_owned(),
                parts: Vec::new(),
                kind,
                stem: icu_normalizer::ComposingNormalizer::new_nfc().normalize(stem).into_owned(),
            });
        };

        let mut numbered = locate_parts(path, base, part_kind)?;
        if matches!(part_kind, PartKind::ZipDisks | PartKind::RarDisks) {
            ensure!(
                !numbered.is_empty(),
                "이웃 폴더에서 분할 파일을 찾을 수 없어요."
            );
        }
        ensure!(
            !numbered.is_empty(),
            "첫 번째 분할 파일을 찾을 수 없어요. {base}"
        );
        for (index, &number) in numbered.keys().enumerate() {
            ensure!(
                number == index + 1,
                "{}번 분할 파일이 없어요. {base}",
                index + 1
            );
        }
        let parts: Vec<PathBuf> = match part_kind {
            PartKind::ZipDisks => {
                let final_part = parent(path).join(format!("{base}.zip"));
                ensure!(
                    final_part.is_file(),
                    "마지막 분할 파일이 없어요. {base}.zip"
                );
                numbered.into_values().chain([final_part]).collect()
            }
            PartKind::RarDisks => {
                let first = parent(path).join(format!("{base}.rar"));
                ensure!(first.is_file(), "첫 번째 분할 파일이 없어요. {base}.rar");
                std::iter::once(first)
                    .chain(numbered.into_values())
                    .collect()
            }
            _ => std::mem::take(&mut numbered).into_values().collect(),
        };
        let stem = if let PartKind::Bytes(format) = part_kind {
            let suffix_length = if format == Format::Zip { 4 } else { 3 };
            &base[..base.len() - suffix_length]
        } else {
            base
        };
        Ok(Self {
            first: parts[0].clone(),
            kind,
            parts,
            stem: icu_normalizer::ComposingNormalizer::new_nfc().normalize(stem).into_owned(),
        })
    }

    pub fn sources(&self) -> &[PathBuf] {
        if self.parts.is_empty() { std::slice::from_ref(&self.first) } else { &self.parts }
    }

    pub fn tracks_all_sources(&self) -> bool {
        !matches!(self.kind, Format::Alz | Format::Egg)
    }

    pub fn plain_zip(&self) -> bool {
        self.kind == Format::Zip && self.parts.is_empty()
    }

    pub fn spanned_zip(&self) -> Option<&Path> {
        (self.kind == Format::Zip && !self.parts.is_empty())
            .then(|| self.parts.last())
            .flatten()
            .filter(|path| {
                path.extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
            })
            .map(PathBuf::as_path)
    }

    pub fn reported_size(&self, size: u64) -> Option<u64> {
        if size == 0
            && matches!(
                self.kind,
                Format::Zstd | Format::Compress | Format::Gzip | Format::Bzip2 | Format::Xz
            )
        {
            None
        } else {
            Some(size)
        }
    }

    pub fn stem(&self) -> &str {
        &self.stem
    }

    pub fn parent(&self) -> &Path {
        parent(&self.first)
    }

    pub fn supports_password(&self) -> bool {
        matches!(self.kind, Format::SevenZip | Format::Rar)
    }

    pub fn open(&self, password: Option<&str>) -> Result<OtherArchive> {
        let mut options = ArchiveOptions::new().with_verify_crc(true);
        if let Some(pass) = password.filter(|_| self.supports_password()) {
            options = options.with_password(pass);
        }
        match (self.kind, self.parts.is_empty()) {
            (Format::Zip, false) => Ok(OtherArchive::Split(Box::new(
                ArchiveFormat::open_multi_volume_zip(&self.parts, options)?,
            ))),
            (Format::SevenZip, false) => Ok(OtherArchive::Split(Box::new(
                ArchiveFormat::open_multi_volume_7z(&self.parts, options)?,
            ))),
            (Format::Rar, false) => {
                let options = options.with_volume_provider(RarParts(self.parts.clone()));
                Ok(OtherArchive::File(Box::new(
                    ArchiveFormat::open_path_with_options(&self.first, options)?,
                )))
            }
            (Format::Lha | Format::Arj, true) => Ok(OtherArchive::Sequential {
                file: File::open(&self.first)?,
                format: if self.kind == Format::Lha {
                    ArchiveFormat::Lha
                } else {
                    ArchiveFormat::Arj
                },
                stream: None,
                next: 0,
            }),
            (Format::Rar | Format::SevenZip, true) => {
                let decoder = if self.kind == Format::Rar {
                    ArchiveFormat::Rar
                } else {
                    ArchiveFormat::SevenZ
                };
                Ok(OtherArchive::File(Box::new(decoder.open_with_options(
                    BufReader::new(File::open(&self.first)?),
                    options,
                )?)))
            }
            _ => Ok(OtherArchive::File(Box::new(
                ArchiveFormat::open_path_with_options(&self.first, options)?,
            ))),
        }
    }
}

struct RarParts(Vec<PathBuf>);

impl VolumeProvider for RarParts {
    fn open_volume(&self, volume_number: u32) -> Option<Box<dyn Read + Send>> {
        let path = self.0.get(volume_number as usize)?;
        Some(Box::new(BufReader::new(File::open(path).ok()?)))
    }
}

pub enum OtherArchive {
    File(Box<UnifiedArchive<BufReader<File>>>),
    // LHA와 ARJ는 목록을 읽은 위치에서 이전 항목을 해제할 수 없다.
    Sequential {
        file: File,
        format: ArchiveFormat,
        stream: Option<Box<UnifiedArchive<BufReader<File>>>>,
        next: usize,
    },
    Split(Box<UnifiedArchive<MultiVolumeReader>>),
}

impl OtherArchive {
    pub fn entries(&mut self) -> Result<Vec<ArchiveEntry>> {
        match self {
            Self::Sequential {
                file,
                format,
                stream,
                next,
            } => {
                *stream = None;
                *next = 0;
                collect(&mut sequential_reader(file, *format)?)
            }
            Self::File(reader) => collect(reader),
            Self::Split(reader) => collect(reader),
        }
    }

    pub fn read(&mut self, index: usize, entry: &ArchiveEntry) -> Result<Vec<u8>> {
        Ok(match self {
            Self::Sequential {
                file,
                format,
                stream,
                next,
            } => {
                if stream.is_none() || index < *next {
                    *stream = Some(Box::new(sequential_reader(file, *format)?));
                    *next = 0;
                }
                let reader = stream.as_mut().context("압축 파일을 열 수 없어요.")?;
                loop {
                    let current = reader
                        .next_entry()?
                        .context("목록에서 항목을 찾을 수 없어요.")?;
                    let ordinal = *next;
                    *next += 1;
                    if ordinal == index {
                        ensure!(
                            current.name() == entry.name()
                                && current.kind() == entry.kind()
                                && current.original_size() == entry.original_size()
                                && current.crc() == entry.crc(),
                            "압축 파일이 변경됐어요. 목록을 새로 고쳐 주세요."
                        );
                        break reader.read(&current)?;
                    }
                    reader.skip(&current)?;
                }
            }
            Self::File(reader) => reader.read(entry)?,
            Self::Split(reader) => reader.read(entry)?,
        })
    }
}

fn sequential_reader(
    file: &File,
    format: ArchiveFormat,
) -> Result<UnifiedArchive<BufReader<File>>> {
    let mut handle = file.try_clone()?;
    handle.rewind()?;
    Ok(format.open_with_options(
        BufReader::new(handle),
        ArchiveOptions::new().with_verify_crc(true),
    )?)
}

fn collect<R: Read + Seek>(reader: &mut UnifiedArchive<R>) -> Result<Vec<ArchiveEntry>> {
    Ok(reader.entries()?)
}

pub const ALZ_PART_FILTERS: &[&str] = &[
    "a??", "b??", "c??", "d??", "e??", "f??", "g??", "h??", "i??", "j??",
];
