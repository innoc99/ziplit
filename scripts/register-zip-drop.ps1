# 설치된 ZipLit의 탐색기 드롭 대상만 사용자별로 등록한다.
param([switch]$SyncOnly)
$ErrorActionPreference = 'Stop'
$family = 'ZipLit.Desktop_mzrkq01nsw0fe'
$package = Get-AppxPackage -Name ZipLit.Desktop | Where-Object PackageFamilyName -eq $family
if (!$package -or @($package).Count -ne 1 -or $package.Status -ne 'Ok') {
    throw 'ZipLit 설치 상태를 확인해 주세요.'
}
$archive = 'HKCU:\Software\Classes\ZipLit.Archive'
# 개발 패키지의 ZIP 연결에만 드롭 대상을 등록한다. 기본 앱과 다른 제품의 연결은 유지한다.
$dropId = '{ACE684E3-6B78-41A7-BF0E-C3C8C1F0315E}'
$server = "HKCU:\Software\Classes\CLSID\$dropId\InprocServer32"
if (!$SyncOnly -or (Test-Path -LiteralPath $server)) {
    $dll = Join-Path $package.InstallLocation 'ziplit_shell.dll'
    if (!(Test-Path -LiteralPath $dll -PathType Leaf)) { throw '탐색기 확장을 찾을 수 없어요.' }
    if (!(Test-Path -LiteralPath $server)) { New-Item -Path $server -Force | Out-Null }
    Set-Item -LiteralPath $server -Value $dll
    Set-ItemProperty -LiteralPath $server -Name ThreadingModel -Value 'Apartment'
    $classes = @()
    if (Test-Path -LiteralPath $archive) { $classes += $archive }
    $openWith = Get-Item -LiteralPath 'Registry::HKEY_CLASSES_ROOT\.zip\OpenWithProgids'
    foreach ($id in $openWith.GetValueNames()) {
        if ($id -notmatch '^AppX[a-z0-9]+$') { continue }
        $appId = Get-ItemPropertyValue -LiteralPath "Registry::HKEY_CLASSES_ROOT\$id\Application" -Name AppUserModelID -ErrorAction SilentlyContinue
        if ($appId -eq "$family!ZipLit") { $classes += "HKCU:\Software\Classes\$id" }
    }
    foreach ($class in $classes) {
        $handler = "$class\shellex\DropHandler"
        if (!(Test-Path -LiteralPath $handler)) { New-Item -Path $handler -Force | Out-Null }
        Set-Item -LiteralPath $handler -Value $dropId
    }
}
if (-not ('ZipLit.Shell' -as [type])) {
    Add-Type -Name Shell -Namespace ZipLit -MemberDefinition '[System.Runtime.InteropServices.DllImport("shell32.dll")] public static extern void SHChangeNotify(int e, uint flags, System.IntPtr a, System.IntPtr b);'
}
[ZipLit.Shell]::SHChangeNotify(0x8000000, 0, [IntPtr]::Zero, [IntPtr]::Zero)
