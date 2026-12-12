use super::*;
use std::io::{Seek, SeekFrom};
use std::time::{Duration, UNIX_EPOCH};
use unalz::archive::AlzArchive;
use unegg::{archive::EggArchive, volume::MultiVolumeReader};

trait ReadSeek: Read + Seek {}
impl<T: Read + Seek> ReadSeek for T {}
type Egg = EggArchive<Box<dyn ReadSeek>>;

// EGG는 파일명 대신 헤더에 저장한 이전·다음 권 ID로 조각을 연결한다.
fn egg_links(path: &Path) -> Result<(u32, u32, u32)> {
    let mut file = BufReader::new(File::open(path)?);
    let mut header = [0; 14];
    file.read_exact(&mut header)?;
    ensure!(&header[..4] == b"EGGA", "EGG 헤더를 읽을 수 없어요.");
    let id = u32::from_le_bytes(header[6..10].try_into()?);
    let mut word = [0; 4];
    loop {
        file.read_exact(&mut word)?;
        match u32::from_le_bytes(word) {
            0x08e28222 => return Ok((id, 0, 0)),
            tag => {
                let mut flags = [0];
                file.read_exact(&mut flags)?;
                let n = if flags[0] & 1 == 0 { 2 } else { 4 };
                word.fill(0);
                file.read_exact(&mut word[..n])?;
                let size = u32::from_le_bytes(word);
                if tag == 0x24f5a262 {
                    ensure!(size >= 8, "EGG 분할 헤더가 손상됐어요.");
                    file.read_exact(&mut word)?;
                    let prev = u32::from_le_bytes(word);
                    file.read_exact(&mut word)?;
                    return Ok((id, prev, u32::from_le_bytes(word)));
                }
                file.seek_relative(i64::from(size))?;
            }
        }
    }
}

pub(crate) fn egg_first_volume(path: &Path) -> Result<PathBuf> {
    let (mut id, mut prev, _) = egg_links(path)?;
    if prev == 0 {
        return Ok(path.to_owned());
    }
    let folder = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut volumes = BTreeMap::<u32, Vec<_>>::new();
    for file in fs::read_dir(folder)? {
        let file = file?;
        let p = file.path();
        if !p.extension().is_some_and(|s| s.eq_ignore_ascii_case("egg"))
            || !file.file_type()?.is_file()
        {
            continue;
        }
        if let Ok((key, before, after)) = egg_links(&p) {
            volumes.entry(key).or_default().push((before, after, p));
        }
    }
    let mut first = path.to_owned();
    while prev != 0 {
        let links = volumes
            .remove(&prev)
            .context("이전 EGG 분할 파일이 없거나 연결 순서가 잘못됐어요.")?;
        let mut candidates = links.into_iter().filter(|(_, next, _)| *next == id);
        let (before, _, p) = candidates
            .next()
            .context("EGG 분할 파일이 같은 묶음인지 확인해 주세요.")?;
        ensure!(
            candidates.next().is_none(),
            "같은 EGG 분할 파일이 둘 이상 있어요."
        );
        first = p;
        id = prev;
        prev = before;
    }
    Ok(first)
}

enum Codec {
    Alz(AlzArchive),
    Egg(Egg),
}

pub(super) struct Decoder {
    codec: Codec,
    members: Vec<Member>,
    solid_files: Option<tempfile::TempDir>,
}

impl Decoder {
    pub(super) fn open(set: &ArchiveSet) -> Result<Self> {
        let (codec, members) = if set.kind == crate::format_name::Format::Alz {
            let alz = AlzArchive::open(
                set.first
                    .to_str()
                    .context("ALZ 파일 경로를 읽을 수 없어요.")?,
            )?;
            ensure!(
                !alz.truncated && !alz.reader.tail().ends_with(b"CLZ\x03"),
                "ALZ 파일이 잘렸거나 다음 분할 파일이 없어요."
            );
            let members = alz
                .entries
                .iter()
                .map(|e| Member {
                    name: normalize(&e.file_name),
                    size: e.uncompressed_size,
                    packed: e.compressed_size,
                    modified: unalz::dostime::dos_datetime_to_systime(e.file_time_date)
                        .map(Modified::System),
                    regular: true,
                    directory: e.is_directory(),
                    encrypted: e.is_encrypted(),
                })
                .collect();
            (Codec::Alz(alz), members)
        } else {
            let reader: Box<dyn ReadSeek> = match MultiVolumeReader::try_open(&set.first)
                .context("EGG 분할 파일이 없거나 연결 정보를 읽을 수 없어요.")?
            {
                Some(reader) => Box::new(reader),
                None => Box::new(BufReader::new(File::open(&set.first)?)),
            };
            let mut egg = EggArchive::open(reader)?;
            let members = egg
                .entries
                .iter_mut()
                .enumerate()
                .map(|(i, e)| {
                    let name = normalize(&e.file_name);
                    // 솔리드 해제기의 작업 폴더에는 원본 이름 대신 항목 번호만 쓴다.
                    if egg.is_solid {
                        e.file_name = i.to_string();
                    }
                    Member {
                        name,
                        size: e.uncompressed_size,
                        packed: e.blocks.iter().map(|b| u64::from(b.compressed_size)).sum(),
                        modified: e
                            .file_time
                            .and_then(|t| t.checked_sub(116444736000000000))
                            .and_then(|t| {
                                UNIX_EPOCH.checked_add(Duration::from_secs(t / 10_000_000))
                            })
                            .map(Modified::System),
                        regular: true,
                        directory: e.is_directory(),
                        encrypted: e.encrypt_info.is_some() || (egg.is_solid && egg.is_encrypted),
                    }
                })
                .collect();
            (Codec::Egg(egg), members)
        };
        Ok(Self {
            codec,
            members,
            solid_files: None,
        })
    }

    pub(super) fn members(&self) -> &[Member] {
        &self.members
    }

    pub(super) fn stage_solid(
        &mut self,
        selected: impl Iterator<Item = usize>,
        cancel: &AtomicBool,
    ) -> Result<()> {
        if let Codec::Egg(egg) = &mut self.codec
            && egg.is_solid
            && self.solid_files.is_none()
        {
            let names: Vec<_> = selected.map(|i| i.to_string()).collect();
            if names.is_empty() {
                return Ok(());
            }
            check_cancel(cancel)?;
            let dir = tempfile::tempdir()?;
            unegg::extract::extract_files(egg, dir.path(), None, false, &names)?;
            check_cancel(cancel)?;
            self.solid_files = Some(dir);
        }
        Ok(())
    }

    pub(super) fn copy_member(
        &mut self,
        index: usize,
        out: &mut impl Write,
        buffer: &mut [u8],
        cancel: &AtomicBool,
        update: impl FnMut(u64),
    ) -> Result<u64> {
        self.stage_solid(std::iter::once(index), cancel)?;
        let expected = self.members[index].size;
        if let Some(dir) = &self.solid_files {
            let mut file = File::open(dir.path().join(index.to_string()))?;
            ensure!(
                file.metadata()?.len() == expected,
                "EGG의 원본 크기가 기록과 달라요."
            );
            return copy(&mut file, out, buffer, cancel, update);
        }
        let mut writer = ProgressWriter {
            out,
            cancel,
            update,
            written: 0,
            limit: expected,
        };
        match &mut self.codec {
            Codec::Alz(alz) => {
                use unalz::{archive::CompressionMethod::*, decompress::*};
                let e = &alz.entries[index];
                alz.reader.seek(SeekFrom::Start(e.data_pos))?;
                let cs = e.compressed_size;
                let input = &mut (&mut alz.reader).take(cs);
                let crc = match e.compression_method {
                    Store => raw::extract_raw(input, &mut writer, cs, expected, None)?,
                    Deflate => deflate::extract_deflate(input, &mut writer, cs, expected, None)?,
                    Bzip2 => bzip2::extract_bzip2(input, &mut writer, cs, expected, None)?,
                    Unknown(n) => bail!("지원하지 않는 ALZ 압축 방식이에요. ({n})"),
                };
                ensure!(crc == e.file_crc, "ALZ 파일의 CRC가 일치하지 않아요.");
            }
            Codec::Egg(egg) => {
                use unegg::{archive::CompressionMethod::*, decompress::*};
                for b in &egg.entries[index].blocks {
                    egg.reader.seek(SeekFrom::Start(b.data_pos))?;
                    let cs = u64::from(b.compressed_size);
                    let us = u64::from(b.uncompressed_size);
                    let input = &mut (&mut egg.reader).take(cs);
                    let before = writer.written;
                    let w = &mut LimitWriter::new(&mut writer, us);
                    let crc = match b.compression_method {
                        Store => store::extract_store(input, w, cs, None)?,
                        Deflate => deflate::extract_deflate(input, w, cs, None)?,
                        Bzip2 => bzip2::extract_bzip2(input, w, cs, None)?,
                        Lzma => lzma::extract_lzma(input, w, cs, us, None)?,
                        Azo => azo::extract_azo(input, w, cs, us, None)?,
                        Unknown(n) => bail!("지원하지 않는 EGG 압축 방식이에요. ({n})"),
                    };
                    ensure!(
                        crc == b.crc32 && writer.written - before == us,
                        "EGG 블록의 크기나 CRC가 일치하지 않아요."
                    );
                }
            }
        }
        ensure!(
            writer.written == expected,
            "압축 항목이 끝까지 복원되지 않았어요."
        );
        Ok(writer.written)
    }
}

struct ProgressWriter<'a, W, F> {
    out: &'a mut W,
    cancel: &'a AtomicBool,
    update: F,
    written: u64,
    limit: u64,
}

impl<W: Write, F: FnMut(u64)> Write for ProgressWriter<'_, W, F> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::other("작업을 취소했어요."));
        }
        if data.len() as u64 > self.limit - self.written {
            return Err(io::Error::other("압축 항목의 원본 크기를 초과했어요."));
        }
        let n = self.out.write(data)?;
        self.written += n as u64;
        (self.update)(self.written);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}
