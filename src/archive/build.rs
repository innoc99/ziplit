use super::*;
use anyhow::Context;
use sevenz_rust2::{
    ArchiveEntry as SevenEntry, ArchiveWriter, EncoderMethod,
    encoder_options::{AesEncoderOptions, Lzma2Options},
};

#[derive(Copy, Clone, Default, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum BuildFormat {
    #[default]
    Zip,
    #[serde(rename = "7z")]
    Seven,
    Sfx,
}
impl BuildFormat {
    fn extension(self) -> &'static str {
        match self {
            Self::Zip => "zip",
            Self::Seven => "7z",
            Self::Sfx => "exe",
        }
    }
}

#[derive(Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BuildOptions {
    pub format: BuildFormat,
    pub level: Option<u8>,
    pub volume_mib: u32,
    pub separate: bool,
}

struct CheckedReader<'a> {
    file: File,
    cancel: &'a AtomicBool,
}
impl Read for CheckedReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        check_cancel(self.cancel).map_err(io::Error::other)?;
        self.file.read(buf)
    }
}

fn seven_zip(
    file: File,
    inputs: Vec<Input>,
    level: u8,
    password: Option<&str>,
    cancel: &AtomicBool,
    mut progress: impl FnMut(usize, u64),
) -> Result<(usize, u64)> {
    let mut writer = ArchiveWriter::new(BufWriter::new(file))?;
    let mut methods = Vec::new();
    if let Some(pass) = password {
        methods.push(AesEncoderOptions::new(pass.into()).into());
    }
    methods.push(if level == 0 {
        EncoderMethod::COPY.into()
    } else {
        Lzma2Options::from_level(level.into()).into()
    });
    writer.set_content_methods(methods);
    writer.set_encrypt_header(false);
    let (mut count, mut bytes) = (0, 0);
    for input in inputs {
        check_cancel(cancel)?;
        let entry = SevenEntry::from_path(&input.path, input.name);
        let reader = if input.directory {
            None
        } else {
            Some(CheckedReader {
                file: File::open(&input.path)?,
                cancel,
            })
        };
        writer.push_archive_entry(entry, reader)?;
        if !input.directory {
            count += 1;
            bytes += input.bytes;
            progress(count, bytes);
        }
    }
    writer.finish()?.flush()?;
    Ok((count, bytes))
}

fn append_sfx(zip: &Path, out: &Path, cancel: &AtomicBool) -> Result<()> {
    let exe = std::env::current_exe()?;
    let mut output = BufWriter::new(File::create_new(out)?);
    let start = io::copy(
        &mut CheckedReader {
            file: File::open(exe)?,
            cancel,
        },
        &mut output,
    )?;
    io::copy(
        &mut CheckedReader {
            file: File::open(zip)?,
            cancel,
        },
        &mut output,
    )?;
    output.write_all(crate::format_name::SFX_MARK)?;
    output.write_all(&start.to_le_bytes())?;
    output.flush()?;
    Ok(())
}

fn split_file(
    file: &Path,
    target: &Path,
    limit: u64,
    cancel: &AtomicBool,
) -> Result<Vec<(PathBuf, PathBuf)>> {
    let mut input = CheckedReader {
        file: File::open(file)?,
        cancel,
    };
    let size = input.file.metadata()?.len();
    let mut parts = Vec::new();
    // 분할 수가 줄어도 예전에 남은 뒷조각과 섞이지 않게 해요.
    let prefix = format!("{}.", target.file_name().unwrap().to_string_lossy()).to_lowercase();
    for entry in fs::read_dir(target.parent().unwrap())? {
        let name = entry?.file_name().to_string_lossy().to_lowercase();
        ensure!(
            !name
                .strip_prefix(&prefix)
                .is_some_and(|s| s.len() >= 3 && s.bytes().all(|b| b.is_ascii_digit())),
            "같은 이름의 분할 파일이 있어요."
        );
    }
    for index in 1..=size.div_ceil(limit) {
        check_cancel(cancel)?;
        let mut name = target.file_name().unwrap().to_os_string();
        name.push(format!(".{index:03}"));
        let staged = file.with_file_name(&name);
        let mut writer = BufWriter::new(File::create_new(&staged)?);
        let n = io::copy(&mut (&mut input).take(limit), &mut writer)?;
        writer.flush()?;
        ensure!(
            n == limit.min(size - (index - 1) * limit),
            "분할 파일의 크기가 달라요."
        );
        parts.push((staged, target.with_file_name(name)));
    }
    Ok(parts)
}

pub fn build_archives(
    target: &Path,
    sources: &[PathBuf],
    opts: &BuildOptions,
    zip: ZipCreation<'_>,
    cancel: &AtomicBool,
    mut notify: impl FnMut(usize, u64, u8),
) -> Result<Summary> {
    if opts.format == BuildFormat::Zip
        && opts.level.is_none()
        && opts.volume_mib == 0
        && !opts.separate
    {
        return zip.create(target, sources, cancel, notify);
    }
    let level = opts.level.unwrap_or(match zip.method {
        Method::Stored => 0,
        Method::Fast => 1,
    });
    ensure!(
        level <= 9 && !sources.is_empty(),
        "압축 설정을 확인해 주세요."
    );
    ensure!(zip.password != Some(""), "암호를 입력해 주세요.");
    ensure!(
        opts.volume_mib == 0 || opts.format != BuildFormat::Sfx,
        "자동 풀림 파일은 분할할 수 없어요."
    );
    ensure!(
        opts.volume_mib == 0 || opts.format != BuildFormat::Zip || zip.password.is_none(),
        "암호 분할 압축은 7Z를 선택해 주세요."
    );
    #[cfg(target_os = "macos")]
    ensure!(opts.format != BuildFormat::Sfx, "압축 설정을 확인해 주세요.");
    let parent = if opts.separate {
        target
    } else {
        target.parent().context("저장 위치를 확인해 주세요.")?
    };
    ensure!(parent.is_dir(), "저장 위치를 확인해 주세요.");
    let mut groups = Vec::new();
    if opts.separate {
        for source in sources {
            let mut name =
                normalized_leaf(source.file_name().context("파일 이름을 읽을 수 없어요.")?);
            name.push(format!(".{}", opts.format.extension()));
            groups.push((
                parent.join(name),
                gather_inputs(std::slice::from_ref(source), cancel)?,
            ));
        }
    } else {
        ensure!(
            target
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case(opts.format.extension())),
            "파일 확장자와 압축 형식이 달라요."
        );
        groups.push((target.to_owned(), gather_inputs(sources, cancel)?));
    }
    let temp = tempfile::tempdir_in(parent)?;
    let mut seen = HashSet::new();
    let mut outputs = Vec::new();
    let mut checks = Vec::new();
    let (mut count, mut bytes) = (0, 0);
    let total = groups.len();
    let span = if zip.verify_after { 50 } else { 99 };
    notify(0, 0, 0);
    for (i, (dest, inputs)) in groups.into_iter().enumerate() {
        ensure!(
            seen.insert(dest.to_string_lossy().to_lowercase()) && !dest.try_exists()?,
            "대상에 같은 이름이 있어요. {}",
            dest.display()
        );
        let folder = temp.path().join(i.to_string());
        fs::create_dir(&folder)?;
        let file = folder.join(if opts.format == BuildFormat::Seven {
            "payload.7z"
        } else {
            "payload.zip"
        });
        ensure!(
            zip.password.is_none() || inputs.iter().any(|f| !f.directory),
            "암호를 설정하려면 파일을 하나 이상 추가해 주세요."
        );
        let mut step = |n, b, p: u8| {
            notify(
                count + n,
                bytes + b,
                ((i * 100 + usize::from(p)) * span / (total * 100)) as u8,
            )
        };
        let mut report = percent_callback(
            inputs.iter().filter(|f| !f.directory).map(|f| f.bytes),
            &mut step,
        );
        let out = File::create_new(&file)?;
        let (n, b) = if opts.format == BuildFormat::Seven {
            seven_zip(out, inputs, level, zip.password, cancel, &mut report)?
        } else if level == 1 && zip.password.is_none() && fast_zip::applies(&inputs) {
            fast_zip::write(out, &inputs, cancel, zip.policy, &mut report)?
        } else {
            write_standard(
                out,
                inputs,
                if level == 0 {
                    Method::Stored
                } else {
                    Method::Fast
                },
                level.into(),
                zip.password,
                cancel,
                &mut report,
            )?
        };
        drop(report);
        count += n;
        bytes += b;
        let parts = if opts.format == BuildFormat::Sfx {
            let exe = folder.join("payload.exe");
            append_sfx(&file, &exe, cancel)?;
            vec![(exe, dest)]
        } else if opts.volume_mib > 0 {
            split_file(
                &file,
                &dest,
                u64::from(opts.volume_mib) * 1024 * 1024,
                cancel,
            )?
        } else {
            vec![(file, dest)]
        };
        checks.push((parts[0].0.clone(), n, b));
        outputs.extend(parts);
    }
    if zip.verify_after {
        notify(0, 0, 50);
        for (i, (file, n, b)) in checks.into_iter().enumerate() {
            let report = verify_archive(&file, zip.password, cancel, |files, bytes, p| {
                notify(
                    files,
                    bytes,
                    50 + ((i * 100 + usize::from(p)) * 49 / (total * 100)) as u8,
                )
            })?;
            ensure!(
                report.count == n && report.bytes == b,
                "생성한 ZIP의 항목 수 또는 크기가 달라요."
            );
        }
    }
    // 모든 형식·조각을 준비한 뒤 게시하고, 중간 실패 시 이번에 옮긴 파일만 회수해요.
    let first = outputs.first().context("저장할 파일이 없어요.")?.1.clone();
    let mut published = Vec::new();
    for (from, to) in outputs {
        check_cancel(cancel)?;
        let staged = TempPath::try_from_path(from)?;
        staged.persist_noclobber(&to).map_err(|e| e.error)?;
        published.push(TempPath::try_from_path(to)?);
    }
    for file in published {
        file.keep()?;
    }
    notify(count, bytes, 100);
    Ok(Summary {
        skipped: 0,
        path: if opts.separate {
            parent.to_owned()
        } else {
            first
        },
        count,
        bytes,
    })
}

pub fn convert(
    source: &Path,
    target: &Path,
    options: &BuildOptions,
    password: Option<&str>,
    cancel: &AtomicBool,
    mut notify: impl FnMut(usize, u64, u8),
) -> Result<Summary> {
    ensure!(
        !options.separate && !target.try_exists()?,
        "같은 이름의 파일이 있어요."
    );
    let stage = tempfile::tempdir()?;
    let unpacked = extract_members(
        source,
        &[],
        Destination::Named(stage.path()),
        cancel,
        Performance::default(),
        password,
        true, // 형식 변환에서는 원본의 메타데이터도 보존해요.
        None,
        |n, b, p| notify(n, b, p / 2),
    )?;
    ensure!(unpacked.skipped == 0, "링크나 특수 파일은 풀 수 없어요.");
    let children = fs::read_dir(unpacked.path)?
        .map(|e| e.map(|f| f.path()))
        .collect::<io::Result<Vec<_>>>()?;
    build_archives(
        target,
        &children,
        options,
        ZipCreation {
            method: Method::Fast,
            policy: Performance::default(),
            password,
            verify_after: true,
        },
        cancel,
        |n, b, p| notify(n, b, 50 + p / 2),
    )
}
