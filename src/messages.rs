use crate::language::{current, translate};

pub fn t(key: &'static str) -> &'static str {
    translate(&current(), key)
}

// 오류에 첨부된 파일 경로나 운영체제 메시지는 번역하지 않는다.
fn detail(code: &str, s: &str) -> String {
    if code == "ko" {
        return s.to_owned();
    }
    let tr = |key: &'static str| translate(code, key);
    if let Some((n, rest)) = s.split_once("번 분할 파일이 없어요. ") {
        if n.parse::<usize>().is_ok() {
            return format!("{} {n} · {rest}", tr("분할 파일이 없어요."));
        }
    }
    if let Some((path, n)) = s.rsplit_once(" · 앞선 압축 파일에서 완료한 파일 ") {
        return format!(
            "{path} · {} {}",
            tr("완료한 파일"),
            n.trim_end_matches('개')
        );
    }
    if let Some((prefix, n)) = s.rsplit_once("완료한 파일 ") {
        if let Some(count) = n.strip_suffix('개').and_then(|v| v.parse::<usize>().ok()) {
            let failed = match prefix {
                "" => String::new(),
                "분할 ZIP을 푸는 중 문제가 생겼어요. " => {
                    format!("{} · ", tr("분할 ZIP을 푸는 중 문제가 생겼어요."))
                }
                "작은 파일 묶음 풀기 실패 · 앞서 " => {
                    format!("{} · ", tr("작은 파일 묶음 풀기 실패"))
                }
                _ => match prefix.strip_suffix(" 풀기 실패 · ") {
                    Some(name) => format!("{} {name} · ", tr("풀기 실패")),
                    None => return s.to_owned(),
                },
            };
            return format!("{failed}{} {count}", tr("완료한 파일"));
        }
    }
    for (pos, _) in s.match_indices(' ').rev() {
        let key = &s[..pos];
        if key.ends_with('.') || key.ends_with("못했어요") {
            let msg = translate(code, key);
            if msg != key {
                return format!("{msg}{}", &s[pos..]);
            }
        }
    }
    translate(code, s).to_owned()
}
pub fn error(err: anyhow::Error) -> String {
    let code = current();
    err.chain()
        .map(|cause| detail(&code, &cause.to_string()))
        .collect::<Vec<_>>()
        .join(": ")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_failures() {
        assert_eq!(
            detail("en", "작은 파일 묶음 풀기 실패 · 앞서 완료한 파일 2개"),
            "Small file batch extraction failed · Files completed 2"
        );
        assert_eq!(
            detail("en", "분할 ZIP을 푸는 중 문제가 생겼어요. 완료한 파일 5개"),
            "Split ZIP extraction failed · Files completed 5"
        );
    }
    #[test]
    fn preserves_names() {
        assert_eq!(
            detail("en", "대상에 같은 이름이 있어요. 작업 홈/파일.pdf"),
            "The destination already exists. 작업 홈/파일.pdf"
        );
        assert_eq!(
            detail("ja", "2번 분할 파일이 없어요. 기록"),
            "分割ファイルがありません。 2 · 기록"
        );
        assert_eq!(detail("zh-Hant", "작업을 취소했어요."), "工作已取消。");
        assert_eq!(detail("zh-Hans", "작업을 취소했어요."), "任务已取消。");
    }
}

pub(crate) fn size_label(bytes: u64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut amount = bytes as f64;
    let mut index = 0;
    while amount >= 1024.0 && index + 1 < units.len() {
        amount /= 1024.0;
        index += 1;
    }
    if index == 0 {
        format!("{bytes} B")
    } else {
        format!("{amount:.1} {}", units[index])
    }
}
