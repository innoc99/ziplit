use super::*;
use std::collections::BTreeSet;
#[cfg(not(windows))]
use std::time::UNIX_EPOCH;

#[derive(serde::Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum Edit {
    Add {
        folder: String,
        sources: Vec<PathBuf>,
    },
    Delete {
        members: Vec<String>,
    },
    Rename {
        member: String,
        name: String,
    },
    Folder {
        folder: String,
        name: String,
    },
    Comment {
        text: String,
    },
    #[serde(skip_deserializing)]
    Replace {
        member: String,
        file: PathBuf,
    },
}

pub fn revision(path: &Path) -> Result<String> {
    let file = File::open(path)?;
    let meta = file.metadata()?;

    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
        };
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
            return Err(io::Error::last_os_error().into());
        }
        let time = (u64::from(info.ftLastWriteTime.dwHighDateTime) << 32)
            | u64::from(info.ftLastWriteTime.dwLowDateTime);
        Ok(format!(
            "{}:{}:{}:{}:{time}",
            info.dwVolumeSerialNumber,
            info.nFileIndexHigh,
            info.nFileIndexLow,
            meta.len()
        ))
    }
    #[cfg(not(windows))]
    {
        let time = meta.modified()?.duration_since(UNIX_EPOCH);
        Ok(format!("{}:{time:?}", meta.len()))
    }
}

fn join(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

fn within(path: &str, root: &str) -> bool {
    path == root || path.strip_prefix(root).is_some_and(|s| s.starts_with('/'))
}

fn leaf(name: &str) -> Result<()> {
    ensure!(!name.contains(['/', '\\']), "파일 이름만 입력해 주세요.");
    checked_relative(name)?;
    Ok(())
}

fn reserve(
    names: &mut BTreeMap<String, bool>,
    name: &str,
    directory: bool,
    explicit: &mut BTreeSet<String>,
) -> Result<()> {
    checked_relative(name)?;
    let key = name.to_lowercase();
    ensure!(
        explicit.insert(key.clone()),
        "같은 위치를 가리키는 항목이 있어요. {name}"
    );
    for (p, _) in key.match_indices('/') {
        ensure!(
            *names.entry(key[..p].to_owned()).or_insert(true),
            "대상에 같은 이름이 있어요. {name}"
        );
    }
    ensure!(
        *names.entry(key).or_insert(directory) == directory,
        "대상에 같은 이름이 있어요. {name}"
    );
    Ok(())
}

pub fn edit_zip(
    path: &Path,
    expected: &str,
    action: &Edit,
    password: Option<&str>,
    cancel: &AtomicBool,
    mut notify: impl FnMut(usize, u64, u8),
) -> Result<Summary> {
    ensure!(
        is_zip(path)
            && ArchiveSet::identify(path)?.plain_zip()
            && !is_reparse(&fs::symlink_metadata(path)?),
        "단일 ZIP에서만 편집할 수 있어요."
    );
    // 같은 ZIP을 연 두 창이 같은 원본을 동시에 교체하지 않도록 편집 중에만 잠가요.
    let mut lock_name = path
        .file_name()
        .context("파일 이름을 읽을 수 없어요.")?
        .to_owned();
    lock_name.push(".ziplit-edit.lock");
    let mut locking = fs::OpenOptions::new();
    locking.write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE;
        locking
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
            .share_mode(0);
    }
    let lock_path = path.with_file_name(lock_name);
    let _lock = locking
        .open(&lock_path)
        .context("다른 작업이 진행 중이에요.")?;
    #[cfg(not(windows))]
    let _cleanup = TempPath::try_from_path(&lock_path)?;
    let mut opts = fs::OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(1 | 4);
    }
    let mut src = ZipArchive::new(BufReader::new(opts.open(path)?))?;
    let check = || -> Result<()> {
        ensure!(
            revision(path)? == expected,
            "압축 파일이 바뀌었어요. 새로 고침해 주세요."
        );
        Ok(())
    };
    check()?;
    ensure!(src.offset() == 0, "단일 ZIP에서만 편집할 수 있어요.");
    ensure!(
        !src.has_duplicate_names(),
        "이름이 중복된 ZIP은 편집할 수 없어요."
    );
    let meta = src.metadata();
    let mut original = Vec::with_capacity(src.len());
    let mut occupied = BTreeMap::new();
    let mut explicit = BTreeSet::new();
    let mut protected = false;
    for i in 0..src.len() {
        let e = meta.entry(i)?;
        let name = normalize(&zip_entry_name(&e)?);
        protected |= e.encrypted();
        reserve(&mut occupied, &name, e.is_dir(), &mut explicit)?;
        original.push((name, e.is_dir(), e.encrypted()));
    }
    let has = |name: &str| !name.is_empty() && original.iter().any(|(p, _, _)| within(p, name));
    let mut inputs = Vec::new();
    let mut folder_to_add = None;
    let mut renamed = None;
    let mut delete = HashSet::new();
    let mut encrypt_inputs = protected;
    match action {
        Edit::Add { folder, sources } => {
            ensure!(
                folder.is_empty() || occupied.get(&folder.to_lowercase()) == Some(&true),
                "현재 폴더의 항목을 선택해 주세요."
            );
            ensure!(!sources.is_empty(), "압축할 파일이나 폴더를 선택해 주세요.");
            inputs = gather_inputs(sources, cancel)?;
            for input in &mut inputs {
                ensure!(
                    input.path.canonicalize()? != path.canonicalize()?,
                    "원본 압축 파일을 추가할 수 없어요."
                );
                input.name = join(folder, &input.name);
            }
        }
        Edit::Delete { members } => {
            ensure!(
                !members.is_empty() && members.iter().all(|p| has(p)),
                "현재 폴더의 항목을 선택해 주세요."
            );
            delete.extend(members.iter().map(String::as_str));
        }
        Edit::Rename { member, name } => {
            leaf(name)?;
            ensure!(has(member), "현재 폴더의 항목을 선택해 주세요.");
            let to = join(
                member.rsplit_once('/').map_or("", |p| p.0),
                &normalize(name),
            );
            ensure!(
                member.eq_ignore_ascii_case(&to) || !occupied.contains_key(&to.to_lowercase()),
                "대상에 같은 이름이 있어요. {to}"
            );
            renamed = Some((member.as_str(), to));
        }
        Edit::Folder { folder, name } => {
            leaf(name)?;
            ensure!(
                folder.is_empty() || occupied.get(&folder.to_lowercase()) == Some(&true),
                "현재 폴더의 항목을 선택해 주세요."
            );
            let to = join(folder, &normalize(name));
            ensure!(
                !occupied.contains_key(&to.to_lowercase()),
                "대상에 같은 이름이 있어요. {to}"
            );
            folder_to_add = Some(to);
        }
        Edit::Replace { member, file } => {
            let entry = original
                .iter()
                .find(|(p, d, _)| p == member && !d)
                .context("현재 폴더의 항목을 선택해 주세요.")?;
            encrypt_inputs = entry.2;
            delete.insert(member);
            let meta = fs::symlink_metadata(file)?;
            ensure!(
                meta.is_file() && !is_reparse(&meta),
                "일반 파일이나 폴더를 선택해 주세요."
            );
            inputs.push(Input {
                path: file.clone(),
                name: member.clone(),
                bytes: meta.len(),
                directory: false,
            });
        }
        Edit::Comment { text } => ensure!(
            text.len() <= u16::MAX as usize,
            "코멘트는 UTF-8 기준 65535바이트까지 입력할 수 있어요."
        ),
    }
    // 기존 암호와 새 항목의 암호가 달라지는 일을 막기 위해 원본도 확인해요.
    if protected && encrypt_inputs && inputs.iter().any(|i| !i.directory) {
        verify_archive(path, password, cancel, |_, _, _| {})?;
    }
    let temp = tempfile::Builder::new()
        .suffix(".zip")
        .tempfile_in(path.parent().context("저장 위치를 확인해 주세요.")?)?;
    let mut writer = ZipWriter::new(BufWriter::new(temp.reopen()?));
    let comment = if let Edit::Comment { text } = action {
        text.as_bytes()
    } else {
        src.comment()
    };
    writer.set_raw_comment(comment.into())?;
    if let Some(ext) = src.raw_zip64_extensible_data_sector() {
        writer.set_raw_zip64_extensible_data_sector(ext.into());
    }
    let mut dest = BTreeMap::new();
    let mut explicit = BTreeSet::new();
    for (i, (name, dir, _)) in original.iter().enumerate() {
        check_cancel(cancel)?;
        if delete.iter().any(|p| within(name, p)) {
            continue;
        }
        let new = renamed
            .as_ref()
            .filter(|(from, _)| within(name, from))
            .map(|(from, to)| format!("{to}{}", &name[from.len()..]));
        reserve(
            &mut dest,
            new.as_deref().unwrap_or(name),
            *dir,
            &mut explicit,
        )?;
        let raw = src.by_index_raw(i)?;
        if let Some(mut new) = new {
            if *dir {
                new.push('/');
            }
            writer.raw_copy_file_rename(raw, new)?;
        } else {
            writer.raw_copy_file(raw)?;
        }
        notify(i + 1, 0, ((i + 1) * 50 / original.len().max(1)) as u8);
    }
    if let Some(folder) = folder_to_add {
        writer.add_directory(folder, SimpleFileOptions::default())?;
    }
    let mut buffer = vec![0; BUFFER];
    for input in inputs {
        check_cancel(cancel)?;
        reserve(&mut dest, &input.name, input.directory, &mut explicit)?;
        let mut opts = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .large_file(input.bytes >= u32::MAX as u64 - BUFFER as u64);
        if input.directory {
            writer.add_directory(input.name, SimpleFileOptions::default())?;
            continue;
        }
        if encrypt_inputs {
            opts = opts.with_aes_encryption(
                zip::AesMode::Aes256,
                password.context("암호를 입력해 주세요.")?,
            );
        }
        writer.start_file(input.name, opts)?;
        let bytes = copy(
            &mut File::open(&input.path)?,
            &mut writer,
            &mut buffer,
            cancel,
            |_| {},
        )?;
        ensure!(bytes == input.bytes, "파일 크기가 바뀌었어요.");
    }
    writer.finish()?.flush()?;
    temp.as_file().sync_all()?;
    let verified = verify_archive(temp.path(), password, cancel, |n, b, p| {
        notify(n, b, 50 + p / 2)
    })?;
    check_cancel(cancel)?;
    drop(src);
    #[cfg(not(windows))]
    temp.as_file()
        .set_permissions(fs::metadata(path)?.permissions())?;
    let temp = temp.into_temp_path();
    check()?;
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::ReplaceFileW;
        let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        if unsafe {
            ReplaceFileW(
                wide(path).as_ptr(),
                wide(&temp).as_ptr(),
                std::ptr::null(),
                0,
                std::ptr::null(),
                std::ptr::null(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error().into());
        }
    }
    #[cfg(not(windows))]
    {
        temp.persist(path)?;
    }
    Ok(Summary {
        skipped: 0,
        path: path.to_owned(),
        ..verified
    })
}
