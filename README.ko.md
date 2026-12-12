<p align="center">
  <img src="./package/Assets/Square150x150Logo.png" width="88" alt="">
</p>
<h1 align="center">ZipLit</h1>
<p align="center"><strong>Windows 11에서 압축 파일을 열어 필요한 항목만 꺼내고 ZIP을 만들어요.</strong></p>
<p align="center"><a href="./README.md">English</a> · 한국어</p>

ZipLit은 AgentLit이 만든 Windows용 압축 앱이에요. ZIP 안에서 파일을 찾아 미리 보고, 필요한 항목만 골라서 풀 수 있어요. 탐색기의 ‘알아서 풀기’는 흩어질 파일을 한 폴더에 모으고 불필요한 이중 폴더를 줄여 줘요. 파일은 PC에서 처리하고, 앱을 시작할 때 광고를 띄우거나 업데이트를 확인하지 않아요.

**Windows 11 x64 · 한국어 인터페이스 · [소스에서 빌드하기](#소스에서-빌드하기) · [MIT](./LICENSE)**

## 빠른 시작

| 작업 | 사용 방법 |
| --- | --- |
| 압축 열기 | **Ctrl+O**를 눌러 압축 파일을 선택해요. |
| 파일 찾기 | **Ctrl+F**로 현재 목록을 검색해요. 미리보기를 지원하는 이미지, 텍스트 파일, PDF를 선택하면 내용을 볼 수 있어요. |
| 선택한 항목 풀기 | **Ctrl**이나 **Shift**로 여러 항목을 선택한 뒤 **풀기**를 눌러요. |
| ZIP 만들기 | **새 압축**을 누르고 파일이나 폴더를 추가해요. |

## 탐색기에서 알아서 풀기

[패키지를 등록](#탐색기-메뉴-등록)한 뒤 지원하는 압축 파일을 우클릭하고 **알아서 풀기**를 선택해요. 예를 들어 `여행.zip`을 풀면 압축 파일 옆에 다음과 같이 저장돼요.

| `여행.zip` 안의 항목 | 저장 결과 |
| --- | --- |
| `사진` 폴더 하나 | `사진/` |
| 위와 같지만 이미 `사진/`이 있는 경우 | 기존 폴더를 보존하고 `사진 (2)/`에 풀어요. |
| `지도.pdf`와 `메모.txt` 두 파일 | `여행/지도.pdf`와 `여행/메모.txt` |

일반 파일이나 폴더가 선택에 포함되면 **ZipLit으로 ZIP으로 압축하기**가 표시돼요. 첫 번째로 선택한 항목 옆에 ZIP을 만들고, 같은 이름이 있으면 번호를 붙여요.

## 지원 형식

| 작업 | 형식 |
| --- | --- |
| 만들기 | ZIP |
| 열기와 풀기 | ZIP, 7z, RAR, TAR 및 압축된 TAR, GZIP, BZIP2, XZ, Zstandard, Unix compress, ALZ, EGG, CAB(무압축, MSZIP, LZX), ARJ, LHA/LZH |
| 내부 파일 탐색과 추출 | CBZ, CBR, CB7, JAR, APK, EPUB |

분할 압축 파일은 모든 조각을 같은 폴더에 넣어 주세요. `.z01` + `.zip`, `.zip.001`, `.7z.001`, `.part1.rar`, 구형 `.r00` 묶음 등을 지원해요. 암호로 보호된 압축 파일은 아직 지원하지 않아요.

## 소스에서 빌드하기

Visual Studio에서 **C++를 사용한 데스크톱 개발**과 Windows SDK를 설치하고 **x64 개발자 PowerShell**을 열어요. Git, Rust 1.95 이상(MSVC x64), npm을 포함한 Node.js 24, WebView2 런타임이 필요해요. PATH에서 `nmake`와 `nasm`(2.14.01 이상)을 실행할 수 있어야 해요.

```powershell
git clone https://github.com/innoc99/ziplit.git
cd ziplit
npm --prefix frontend ci
npm --prefix frontend run build
cargo build --locked --release --workspace --target x86_64-pc-windows-msvc
.\target\x86_64-pc-windows-msvc\release\ziplit.exe
```

실행 파일에 React 화면이 포함돼요. 화면을 수정했다면 Rust를 컴파일하기 전에 프런트엔드를 다시 빌드해 주세요.

### 탐색기 메뉴 등록

실행 파일만 열면 우클릭 메뉴는 등록되지 않아요. 아래 명령으로 테스트하고 Windows 패키지를 만들어요. PowerShell 7과 Windows SDK의 MakeAppx, MakePri가 필요해요.

```powershell
cargo test --locked --workspace --target x86_64-pc-windows-msvc
pwsh -NoProfile -File .\scripts\package.ps1
```

생성된 `target/windows-package/ZipLit-x64.msix`는 서명되지 않은 패키지예요. 배포할 때는 매니페스트의 게시자와 일치하는 인증서로 서명해 주세요. 개발자 모드를 켠 Windows에서 테스트하려면 로그인한 사용자의 PowerShell에서 저장소 최상위 폴더로 이동한 뒤 아래 명령으로 패키지 폴더를 등록해요.

```powershell
Add-AppxPackage -Register (Resolve-Path .\target\windows-package\layout\AppxManifest.xml).Path
```

## 문제 신고와 라이선스

[문제를 신고할 때](https://github.com/innoc99/ziplit/issues)는 압축 형식, 재현 순서, **도움말 → ZipLit에 대하여**에 표시된 버전을 적어 주세요. 개인 파일과 경로는 빼고 테스트용 예시를 사용해 주세요.

ZipLit에는 [MIT 라이선스](./LICENSE)가 적용돼요. [shadcn/ui](./frontend/src/components/ui/LICENSE.md)를 비롯한 외부 구성 요소는 각 프로젝트의 라이선스를 따라요.
