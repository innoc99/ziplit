<p align="center">
  <img src="./package/Assets/Square150x150Logo.png" width="88" alt="">
</p>
<h1 align="center">ZipLit</h1>
<p align="center"><strong>Browse archives, extract just what you need, and create ZIPs on Windows 11.</strong></p>
<p align="center">English · <a href="./README.ko.md">한국어</a></p>

ZipLit is a local archive manager by AgentLit. Find a file inside a ZIP, preview it, and extract it without unpacking the whole archive. For everyday use, Smart Extract keeps loose files together and avoids unnecessary nested folders. No ads or update checks at startup.

**Windows 11 x64 · Korean interface · [Build from source](#build-from-source) · [MIT](./LICENSE)**

## Quick start

| Task | In ZipLit |
| --- | --- |
| Open an archive | Press **Ctrl+O** and choose a file. |
| Find a file | Press **Ctrl+F** to search the current list. Select a supported image, text file, or PDF to preview it. |
| Extract a selection | Select entries with **Ctrl** or **Shift**, then choose **풀기** (Extract). |
| Create a ZIP | Choose **새 압축** (New archive) and add files or folders. |

## Smart Extract in File Explorer

After [registering the package](#file-explorer-setup), right-click a supported archive and choose **알아서 풀기** (Smart Extract). Here’s where the contents of `Trip.zip` land, next to the archive.

| Inside `Trip.zip` | Result |
| --- | --- |
| One folder named `Photos` | `Photos/` |
| The same folder, but `Photos/` already exists | `Photos (2)/`, leaving the original intact |
| Two files, `map.pdf` and `notes.txt` | `Trip/map.pdf` and `Trip/notes.txt` |

If the selection includes a regular file or folder, Explorer offers **ZipLit으로 ZIP으로 압축하기** (Create ZIP with ZipLit). The ZIP appears beside the first selected item. A number is added if the name is taken.

## Formats

| Operation | Supported formats |
| --- | --- |
| Create | ZIP |
| Browse and extract | ZIP, 7z, RAR, TAR and compressed TAR, GZIP, BZIP2, XZ, Zstandard, Unix compress, ALZ, EGG, CAB (uncompressed, MSZIP, LZX), ARJ, LHA/LZH |
| Browse and extract as archives | CBZ, CBR, CB7, JAR, APK, EPUB |

Keep all parts of a split archive in one folder. Supported sets include `.z01` + `.zip`, `.zip.001`, `.7z.001`, `.part1.rar` and older `.r00` sets. Password-protected archives are currently unsupported.

## Build from source

Use an **x64 Developer PowerShell for Visual Studio** with the Desktop development with C++ workload and Windows SDK. Install Git, Rust 1.95 or later (MSVC x64), Node.js 24 with npm, and the WebView2 Runtime. Make sure `nmake` and `nasm` (2.14.01 or later) are on your PATH.

```powershell
git clone https://github.com/innoc99/ziplit.git
cd ziplit
npm --prefix frontend ci
npm --prefix frontend run build
cargo build --locked --release --workspace --target x86_64-pc-windows-msvc
.\target\x86_64-pc-windows-msvc\release\ziplit.exe
```

The executable embeds the React frontend. Rebuild the frontend before compiling Rust whenever you change the UI.

### File Explorer setup

Running the executable alone does not register the context menu. To run the tests and build the Windows package, use PowerShell 7 and the Windows SDK tools MakeAppx and MakePri.

```powershell
cargo test --locked --workspace --target x86_64-pc-windows-msvc
pwsh -NoProfile -File .\scripts\package.ps1
```

The output at `target/windows-package/ZipLit-x64.msix` is unsigned. For distribution, sign it with a certificate matching the manifest publisher. To test the unpacked layout on a Windows development machine with Developer Mode enabled, run this from the repository root in the signed-in user's session.

```powershell
Add-AppxPackage -Register (Resolve-Path .\target\windows-package\layout\AppxManifest.xml).Path
```

## Feedback and license

[Report a problem](https://github.com/innoc99/ziplit/issues) with the archive format, steps to reproduce, and version from **도움말 → ZipLit에 대하여** (Help → About ZipLit). Please use synthetic examples and omit private files and paths.

ZipLit is released under the [MIT License](./LICENSE). Third-party components retain their own licenses, including [shadcn/ui](./frontend/src/components/ui/LICENSE.md).
