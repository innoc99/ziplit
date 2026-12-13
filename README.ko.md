<p align="center">
  <img src="./package/Assets/Square150x150Logo.png" width="88" alt="">
</p>
<h1 align="center">ZipLit</h1>
<p align="center"><strong>Windows 11에서 압축 파일을 열어 필요한 항목만 꺼내고 ZIP을 만들어요.</strong></p>
<p align="center"><a href="./README.md">English</a> · 한국어</p>

![제주 여행 ZIP에서 선택한 파노라마 이미지를 목록 아래에 표시한 ZipLit](./docs/screenshots/preview.png)

## ZipLit을 쓰는 세 가지 이유

- **풀기 전에 확인해요.** 사진 한 장이 필요할 때 ZIP 전체를 풀 필요가 없어요. 이미지, PDF, 텍스트를 미리 보고 원하는 파일만 꺼내세요.
- **다운로드 폴더를 깔끔하게 유지해요.** 탐색기에서 **알아서 풀기**를 누르면 흩어진 파일은 한 폴더에 모으고, 이미 한 폴더로 묶여 있으면 그대로 꺼내요. 이름이 겹치면 새 폴더에 번호를 붙여요.
- **광고 없이 바로 시작해요.** AgentLit이 만든 ZipLit은 PC에서 파일을 처리해요. 광고를 띄우거나 시작할 때 업데이트를 확인하지 않아요.

**Windows 11 x64 · 5개 언어 · [소스에서 빌드하기](#소스에서-빌드하기) · [MIT](./LICENSE)**

## 빠른 시작

| 작업 | 사용 방법 |
| --- | --- |
| 압축 열기 | **Ctrl+O**를 눌러 압축 파일을 선택해요. |
| 파일 찾기 | **Ctrl+F**로 현재 목록을 검색해요. 미리보기를 지원하는 이미지, 텍스트 파일, PDF를 선택하면 내용을 볼 수 있어요. |
| 선택한 항목 풀기 | **Ctrl**이나 **Shift**로 여러 항목을 선택한 뒤 **풀기**를 눌러요. |
| ZIP 만들기 | **새 압축**을 누르고 파일이나 폴더를 추가해요. |

### ZIP 만들기

<p align="center"><img src="./docs/screenshots/create.png" width="490" alt="새 ZIP에 담을 파일 네 개를 확인하는 창"></p>

암호를 걸려면 **고급 옵션**을 펼쳐 같은 암호를 두 번 입력하세요. AES-256으로 파일 내용을 보호하며 파일 이름은 목록에 표시돼요. 탐색기 우클릭으로 압축하면 일반 ZIP을 만들어요.

목록에서 압축할 항목을 확인하고 **저장 위치 선택**을 누르세요. 압축하는 동안 창 아래에서 진행률을 확인하거나 작업을 취소할 수 있어요.

![처리한 파일 수와 용량, 진행률, 취소 버튼이 보이는 상태 표시줄](./docs/screenshots/progress.png)

## 설정

**보기 → 설정…**을 선택하거나 **Ctrl+,**를 눌러요. 처음에는 Windows 표시 언어에 따라 한국어, 영어, 일본어, 중국어 간체 또는 번체로 시작해요. 그 외 언어에서는 영어로 열려요. **언어 / Language**를 바꾸면 다음에 여는 탐색기 우클릭 메뉴와 진행 창에도 적용돼요.

- **기본 설정**에서 최근 압축 파일 기록을 끄거나 ZIP 압축 방식을 바꿀 수 있어요. 풀기 위치 선택 창은 기본적으로 원본 압축 파일이 있는 폴더에서 열려요.
- **성능**의 기본값은 **균형**이에요. 다른 작업을 함께 할 때는 **저부하**를, 최대 4개까지 병렬로 처리하려면 **고성능**을 선택해요.
- **고급 설정**에서 최대 스레드 수, CPU 부하와 디스크 지연에 따른 자동 조절, ZIP 입력 버퍼를 바꿀 수 있어요. 기본 화면에서 작업 모드를 다시 고르면 고급 설정이 초기화돼요. 성능 설정은 앱에서 새로 시작하는 작업에 적용돼요.

<details>
<summary>설정 화면 보기</summary>

![기본 풀기 위치와 균형 모드가 선택된 성능 슬라이더](./docs/screenshots/settings.png)

</details>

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

분할 압축 파일은 모든 조각을 같은 폴더에 넣어 주세요. `.z01` + `.zip`, `.zip.001`, `.7z.001`, `.part1.rar`, 구형 `.r00` 묶음 등을 지원해요.

암호로 보호된 단일 ZIP, 7z, RAR은 전체 또는 선택한 항목만 풀 수 있어요. 파일 이름까지 암호화된 7z·RAR은 목록을 열 때도 암호를 입력해요. 단일 ZIP에서는 지원하는 파일을 미리 보거나 기본 앱으로 열 수 있어요. 기본 앱으로 열면 암호가 풀린 임시 복사본이 생겨요. 탐색기의 **알아서 풀기**에서도 필요한 경우 암호를 물어요.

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

## 번역 기여

[공통 번역 파일](./locales.json)에서 언어별 번역을 수정할 수 있어요. 새 언어는 영어 항목 전체를 복사하고 언어 태그를 붙여 주세요. 한국어 키와 앞뒤 공백은 유지하고 값만 번역해요. `_name`에는 해당 언어의 이름을, `_windows`에는 공백으로 구분한 소문자 16진수 Windows 언어 ID를 적어요. 네 자리 지역별 ID가 두 자리 기본 언어 ID보다 우선해요. 위 테스트와 빌드를 실행한 뒤 언어 메뉴에서 문구를 확인해 주세요.

## 문제 신고와 라이선스

[문제를 신고할 때](https://github.com/innoc99/ziplit/issues)는 압축 형식, 재현 순서, **도움말 → ZipLit에 대하여**에 표시된 버전을 적어 주세요. 개인 파일과 경로는 빼고 테스트용 예시를 사용해 주세요.

ZipLit에는 [MIT 라이선스](./LICENSE)가 적용돼요. [shadcn/ui](./frontend/src/components/ui/LICENSE.md)를 비롯한 외부 구성 요소는 각 프로젝트의 라이선스를 따라요.
