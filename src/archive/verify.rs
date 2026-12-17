use super::*;

/// 디코더가 제공하는 크기·체크섬·인증 검사를 끝까지 실행해요.
pub fn verify_archive(
    source: &Path,
    password: Option<&str>,
    cancel: &AtomicBool,
    mut notify: impl FnMut(usize, u64, u8),
) -> Result<Summary> {
    notify(0, 0, 0);
    check_cancel(cancel)?;
    let set = ArchiveSet::identify(source)?;
    let mut archive = OpenArchive::read_with_password(&set, password)?;
    let (count, bytes) = verify_contents(
        &mut archive,
        set.plain_zip() || set.supports_password(),
        password,
        cancel,
        &mut notify,
    )?;
    notify(count, bytes, 100);
    Ok(Summary {
        skipped: 0,
        path: source.to_owned(),
        count,
        bytes,
    })
}

pub(super) fn verify_contents(
    archive: &mut OpenArchive,
    supports_password: bool,
    password: Option<&str>,
    cancel: &AtomicBool,
    mut notify: impl FnMut(usize, u64, u8),
) -> Result<(usize, u64)> {
    let members = archive.members()?;
    let files = || members.iter().enumerate().filter(|(_, m)| !m.directory);
    for member in &members {
        check_cancel(cancel)?;
        ensure!(
            member.regular && (!member.directory || member.size == 0),
            "이 항목은 검사할 수 없어요. {}",
            member.name
        );
        if member.encrypted {
            ensure!(
                supports_password,
                "이 항목은 검사할 수 없어요. {}",
                member.name
            );
            if password.is_none() {
                return Err(PasswordRequired.into());
            }
        }
    }
    let mut progress = percent_callback(files().map(|(_, m)| m.size), &mut notify);
    let (count, bytes) = if let OpenArchive::Spanned(reader) = archive {
        let mut sink = VerifySink {
            cancel,
            progress: &mut progress,
            count: 0,
            bytes: 0,
            current: 0,
        };
        reader.extract(&mut sink)?;
        ensure!(
            sink.count == files().count(),
            "압축 파일의 항목 수가 달라요."
        );
        (sink.count, sink.bytes)
    } else {
        if let OpenArchive::Korean(decoder) = archive {
            decoder.stage_solid(files().map(|(index, _)| index), cancel)?;
        }
        let (mut count, mut bytes) = (0, 0);
        let mut buffer = vec![0; BUFFER];
        for (index, member) in files() {
            check_cancel(cancel)?;
            let update = |partial| progress(count, bytes + partial);
            let result = match archive {
                OpenArchive::Zip(reader) if member.encrypted => reader
                    .by_index_decrypt(index, password.unwrap_or_default().as_bytes())
                    .map_err(anyhow::Error::from)
                    .and_then(|file| {
                        copy_zip(
                            file,
                            member.size,
                            &mut io::sink(),
                            &mut buffer,
                            cancel,
                            update,
                        )
                    }),
                _ => archive.copy_member(
                    index,
                    member.size,
                    &mut io::sink(),
                    &mut buffer,
                    cancel,
                    update,
                ),
            };
            bytes +=
                result.with_context(|| format!("항목을 검사하지 못했어요. {}", member.name))?;
            count += 1;
            progress(count, bytes);
        }
        (count, bytes)
    };
    check_cancel(cancel)?;
    Ok((count, bytes))
}

struct VerifySink<'a, F> {
    cancel: &'a AtomicBool,
    progress: F,
    count: usize,
    bytes: u64,
    current: u64,
}

impl<F: FnMut(usize, u64)> rarchive::Sink for VerifySink<'_, F> {
    fn begin(&mut self, entry: &rarchive::Entry) -> io::Result<bool> {
        check_cancel(self.cancel).map_err(io::Error::other)?;
        self.current = 0;
        Ok(!entry.is_dir)
    }

    fn data(&mut self, data: &[u8]) -> io::Result<()> {
        check_cancel(self.cancel).map_err(io::Error::other)?;
        self.current += data.len() as u64;
        (self.progress)(self.count, self.bytes + self.current);
        Ok(())
    }

    fn end(&mut self, entry: &rarchive::Entry) -> io::Result<()> {
        if entry.is_dir {
            return Ok(());
        }
        if self.current != entry.size {
            return Err(io::Error::other("분할 ZIP의 기록과 실제 크기가 달라요."));
        }
        self.count += 1;
        self.bytes += self.current;
        (self.progress)(self.count, self.bytes);
        Ok(())
    }
}
