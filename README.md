<p align="center">
  <img src="./package/Assets/Square150x150Logo.png" width="88" alt="">
</p>
<h1 align="center">ZipLit</h1>
<p align="center"><strong>Browse archives, extract just what you need, and create ZIPs on Windows 11.</strong></p>
<p align="center">English · <a href="./README.ko.md">한국어</a></p>

![ZipLit previewing a panoramic image below the file list in a Jeju travel archive](./docs/screenshots/en-preview.png)

## Why ZipLit?

- **Find the right file before extracting.** Need one photo from a whole trip? Preview images, PDFs, and text inside a ZIP, then extract just the files you want.
- **Keep Downloads tidy.** Smart Extract in File Explorer groups loose files into one folder and skips the extra wrapper when there’s already a single folder. If the folder name is taken, ZipLit adds a number.
- **Get straight to work.** Built by AgentLit, ZipLit processes files on your PC with no ads and no update checks at startup.

**Windows 11 x64 · 5 languages · [Build from source](#build-from-source) · [MIT](./LICENSE)**

## Quick start

| Task | In ZipLit |
| --- | --- |
| Open an archive | Press **Ctrl+O** and choose a file. |
| Find a file | Press **Ctrl+F** to search the current list. Select a supported image, text file, or PDF to preview it. |
| Extract a selection | Select entries with **Ctrl** or **Shift**, then choose **Extract**. |
| Create an archive | Choose **New archive** and add files or folders. |

Use the **File** menu to extract beside the archive, to the Desktop, or to Downloads. Quick extraction numbers conflicting names. Choose **Extract** and extract directly into the selected folder to skip or overwrite existing files. You can also drag selected archive entries into Explorer.

### Create an archive

<p align="center"><img src="./docs/screenshots/en-create.png" width="490" alt="Four files ready to add to a new ZIP"></p>

Choose ZIP, 7Z, or a Windows self-extracting file under **Archive format**. Expand **Advanced options** to choose a compression level, split into volumes, create one archive per item, or verify the result. Choose 7Z for password-protected volumes. A self-extracting file runs Smart Extract beside itself on Windows.

To set a password, expand **Advanced options** and enter the same password twice. AES-256 protects file contents. File names remain visible. For sharing across apps, use an ASCII password. Unicode file names are supported, but apps may encode non-ASCII passwords differently. Creating a ZIP from the File Explorer context menu produces a regular ZIP.

Review the files and click **Choose save location**. Track progress or cancel the job in the status bar at the bottom of the window.

![Status bar with file count, bytes processed, progress, and a Cancel button](./docs/screenshots/en-progress.png)

### Editing and finding archive entries

Open a single-volume ZIP and use **Edit** or right-click an entry to add, rename, or delete files and folders. You can also edit the archive comment. After changing a document in its default app, return to ZipLit to review and apply the change. **Check external changes** reopens the review. ZipLit verifies the new archive before replacing the original.

Searching an archive includes its subfolders. Use **View** for a flat file list, icon view, image thumbnails, or an extension filter. The **File** menu includes archive properties and conversion to a new ZIP or 7Z file.

## Settings

ZipLit starts in light mode. In Settings, choose Follow system settings, Light, or Dark. Explorer compression dialogs use the same preference.

Open **View → Settings…** or press **Ctrl+,**. ZipLit follows Windows by default and supports English, Korean, Japanese, Simplified Chinese, and Traditional Chinese. Other languages fall back to English. Changes to **Language** also apply the next time you open the File Explorer menu or its progress window.

- **General** lets you turn off recent archive history, choose fast compression or storage without compression, and set where the extraction dialog opens. It starts in the archive’s folder by default.
- **Performance** starts in **Balanced** mode. Choose **Low load** to keep working on other tasks or **High performance** to use up to four workers.
- **Advanced** lets you adjust the thread limit, CPU and disk controls, and ZIP input buffer. Choosing a preset resets these overrides. Performance settings apply to new jobs started in the app.

<details>
<summary>Show settings</summary>

![General settings with extraction options and the performance slider set to Balanced](./docs/screenshots/en-settings.png)

</details>

ZipLit normalizes decomposed Korean names when listing, creating, and extracting archives. To normalize the name of an existing standalone ZIP, right-click it in the ZipLit file list and choose **Normalize filename**. To see and extract Mac metadata, enable **Show and extract __MACOSX folders** in Settings.

## Smart Extract in File Explorer

After [registering the package](#file-explorer-setup), right-click a supported archive and choose **Smart Extract**. Here’s where the contents of `Trip.zip` land, next to the archive.

| Inside `Trip.zip` | Result |
| --- | --- |
| One folder named `Photos` | `Photos/` |
| The same folder, but `Photos/` already exists | `Photos (2)/`, leaving the original intact |
| Two files, `map.pdf` and `notes.txt` | `Trip/map.pdf` and `Trip/notes.txt` |

If the selection includes a regular file or folder, Explorer offers **Create ZIP with ZipLit**. The ZIP appears beside the first selected item. A number is added if the name is taken.

## Formats

| Operation | Supported formats |
| --- | --- |
| Create | ZIP, 7Z, Windows self-extracting files (.exe) |
| Browse and extract | ZIP, 7z, RAR, TAR and compressed TAR, GZIP, BZIP2, XZ, Zstandard, Unix compress, ALZ, EGG, CAB (uncompressed, MSZIP, LZX), ARJ, LHA/LZH |
| Browse and extract as archives | CBZ, CBR, CB7, JAR, APK, EPUB |

Keep all parts of a split archive in one folder. Supported sets include `.z01` + `.zip`, `.zip.001`, `.7z.001`, `.part1.rar` and older `.r00` sets.

You can extract all or selected items from password-protected single-volume ZIP, 7z, and RAR archives. If a 7z or RAR archive has encrypted file names, enter its password to see the list. For single-volume ZIP files, you can also preview supported entries or open them in their default app. Opening an entry in another app creates a decrypted temporary copy. **Smart Extract** in File Explorer prompts for a password when needed.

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

## Contribute a translation

Edit the [shared translations](./locales.json). To add a language, copy the English object under a new language tag. Translate the values, keeping the Korean keys and any leading or trailing spaces intact. Set `_name` to the native language name and `_windows` to space-separated lowercase hexadecimal Windows language IDs. Four-digit IDs take precedence over two-digit primary IDs. Run the tests and build above, then check the language in Settings.

## Feedback and license

[Report a problem](https://github.com/innoc99/ziplit/issues) with the archive format, steps to reproduce, and version from **Help → About ZipLit**. Please use synthetic examples and omit private files and paths.

ZipLit is released under the [MIT License](./LICENSE). Third-party components retain their own licenses, including [shadcn/ui](./frontend/src/components/ui/LICENSE.md).
