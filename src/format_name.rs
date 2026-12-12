use std::path::Path;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Format {
    Zip,
    SevenZip,
    Rar,
    Tar,
    Gzip,
    Bzip2,
    Xz,
    Zstd,
    Compress,
    Cab,
    Arj,
    Lha,
    Alz,
    Egg,
}

// 기본 확장자는 탐색기 메뉴와 두 파일 선택기에서도 같은 목록을 사용한다.
pub const EXTENSIONS: &[(Format, &[&str])] = &[
    (Format::Zip, &["zip", "cbz", "jar", "apk", "epub"]),
    (Format::SevenZip, &["7z", "cb7"]),
    (Format::Rar, &["rar", "cbr"]),
    (Format::Tar, &["tar", "tgz", "tbz", "tbz2", "txz", "tzst"]),
    (Format::Gzip, &["gz"]),
    (Format::Bzip2, &["bz2"]),
    (Format::Xz, &["xz"]),
    (Format::Zstd, &["zst"]),
    (Format::Compress, &["z"]),
    (Format::Alz, &["alz"]),
    (Format::Egg, &["egg"]),
    (Format::Cab, &["cab"]),
    (Format::Arj, &["arj"]),
    (Format::Lha, &["lha", "lzh"]),
];

pub fn format(path: &Path) -> Option<Format> {
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    let (base, ext) = name.rsplit_once('.')?;
    if base.ends_with(".tar") && matches!(ext, "gz" | "bz2" | "xz" | "z" | "zst") {
        return Some(Format::Tar);
    }
    if let Some((kind, _)) = EXTENSIONS.iter().find(|(_, group)| group.contains(&ext)) {
        return Some(*kind);
    }
    Some(match ext {
        ext if alz_part_number(ext).is_some() && is_alz_volume(path) => Format::Alz,
        digits if digits.len() >= 3 && digits.bytes().all(|byte| byte.is_ascii_digit()) => {
            if base.ends_with(".zip") {
                Format::Zip
            } else if base.ends_with(".7z") {
                Format::SevenZip
            } else {
                return None;
            }
        }
        ext if ext.len() >= 3
            && ext.starts_with('z')
            && ext[1..].bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            Format::Zip
        }
        ext if ext.len() == 3
            && ext.starts_with('r')
            && ext[1..].bytes().all(|byte| byte.is_ascii_digit()) =>
        {
            Format::Rar
        }
        _ => return None,
    })
}

// .e01 등은 다른 형식에서도 쓰므로 분할 헤더가 있는 실제 파일만 인식한다.
fn is_alz_volume(path: &Path) -> bool {
    use std::io::Read;
    let mut signature = [0; 4];
    std::fs::File::open(path)
        .and_then(|mut f| f.read_exact(&mut signature))
        .is_ok()
        && &signature == b"ALZ\x01"
}

pub fn alz_part_number(ext: &str) -> Option<usize> {
    let [letter, a, b] = *ext.as_bytes() else {
        return None;
    };
    let letter = letter.to_ascii_lowercase();
    if !(b'a'..=b'j').contains(&letter) || !a.is_ascii_digit() || !b.is_ascii_digit() {
        return None;
    }
    Some(1 + (letter - b'a') as usize * 100 + (a - b'0') as usize * 10 + (b - b'0') as usize)
}
