"""macOS용 앱과 Finder 빠른 동작을 target/macos에 만든다."""
import json
import plistlib
from pathlib import Path
import shutil
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
OUTPUT = ROOT / "target/macos"

# Finder가 전달한 경로를 각각 독립적인 인자로 유지한다.
COMMAND = r'''
set -eu
target=""
sources=()
for item in "$@"; do
    if [[ -f "$item" && "$item" == *.[zZ][iI][pP] ]]; then
        if [[ -n "$target" ]]; then
            echo '대상 ZIP을 하나만 선택해 주세요.' >&2
            exit 1
        fi
        target="$item"
    else
        sources+=("$item")
    fi
done
if [[ -z "$target" || "$#" -lt 2 ]]; then
    echo '대상 ZIP 하나와 추가할 파일 또는 폴더를 함께 선택해 주세요.' >&2
    exit 1
fi
exec /usr/bin/open -n -b net.agentlit.ziplit --args --add-to-zip -- "$target" "${sources[@]}"
'''


def workflow():
    action = {
        "AMAccepts": {"Container": "List", "Optional": True, "Types": ["com.apple.cocoa.string"]},
        "AMProvides": {"Container": "List", "Types": ["com.apple.cocoa.string"]},
        "AMActionVersion": "2.0.3",
        "AMApplication": ["Automator"],
        "AMParameterProperties": {k: {} for k in ("COMMAND_STRING", "CheckedForUserDefaultShell", "inputMethod", "shell", "source")},
        "ActionBundlePath": "/System/Library/Automator/Run Shell Script.action",
        "ActionName": "Run Shell Script",
        "ActionParameters": {"COMMAND_STRING": COMMAND, "CheckedForUserDefaultShell": True,
                             "inputMethod": 1, "shell": "/bin/bash", "source": ""},
        "BundleIdentifier": "com.apple.RunShellScript",
        "Class Name": "RunShellScriptAction",
        "InputUUID": "0BF03A85-7E0B-4C9A-B511-9F7F4A45A6F4",
        "OutputUUID": "49624895-C109-47DF-A0EA-55792B8674FF",
        "UUID": "115F9A35-A84C-4225-8D29-FC6A76A2F361",
    }
    return {
        "AMApplicationBuild": "523",
        "AMApplicationVersion": "2.10",
        "AMDocumentVersion": "2",
        "actions": [{"action": action, "isViewVisible": True}],
        "connectors": {},
        "workflowMetaData": {
            "workflowTypeIdentifier": "com.apple.Automator.servicesMenu",
            "serviceApplicationBundleID": "com.apple.finder",
            "serviceApplicationPath": "/System/Library/CoreServices/Finder.app",
            "serviceInputTypeIdentifier": "com.apple.Automator.fileSystemObject",
            "serviceOutputTypeIdentifier": "com.apple.Automator.nothing",
            "serviceProcessesInput": False,
            "inputTypeIdentifier": "com.apple.Automator.fileSystemObject",
            "outputTypeIdentifier": "com.apple.Automator.nothing",
            "presentationMode": 11,
        },
    }


def write_plist(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(plistlib.dumps(data))


def package():
    if sys.platform != "darwin":
        raise SystemExit("Mac에서 실행해 주세요.")
    for args in (["npm", "--prefix", "frontend", "ci"], ["npm", "--prefix", "frontend", "run", "build"],
                 ["cargo", "build", "--release", "--locked", "-p", "ziplit"]):
        subprocess.run(args, cwd=ROOT, check=True)
    app = OUTPUT / "ZipLit.app"
    binary = app / "Contents/MacOS/ziplit"
    binary.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(ROOT / "target/release/ziplit", binary)
    version = json.loads((ROOT / "tauri.conf.json").read_text())["version"]
    write_plist(app / "Contents/Info.plist", {
        "CFBundleIdentifier": "net.agentlit.ziplit", "CFBundleExecutable": "ziplit",
        "CFBundleName": "ZipLit", "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": version, "CFBundleVersion": version,
        "NSHighResolutionCapable": True,
    })
    subprocess.run(["codesign", "--force", "--sign", "-", app], check=True)
    service = OUTPUT / "ZipLit - ZIP에 추가.workflow/Contents"
    write_plist(service / "Info.plist", {"NSServices": [{
        "NSMenuItem": {"default": "ZipLit - ZIP에 추가"},
        "NSMessage": "runWorkflowAsService", "NSPortName": "Automator",
        "NSRequiredContext": {"NSApplicationIdentifier": "com.apple.finder"},
        "NSSendFileTypes": ["public.item"],
    }]})
    write_plist(service / "document.wflow", workflow())


if __name__ == "__main__":
    package()
