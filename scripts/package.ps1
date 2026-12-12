param([string]$MakeAppx, [string]$ReleaseFrom, [switch]$Minor)
$ErrorActionPreference = 'Stop'
$project = Split-Path -Parent $PSScriptRoot
Push-Location -LiteralPath $project
try {
    if ($Minor -and !$ReleaseFrom) { throw '직전 배포 버전이 필요해요.' }
    $versionArgs = @()
    if ($ReleaseFrom) { $versionArgs += $ReleaseFrom }
    if ($Minor) { $versionArgs += '--minor' }
    & node scripts/product-version.mjs @versionArgs
    if ($LASTEXITCODE) { exit $LASTEXITCODE }

    & npm --prefix frontend ci --no-audit --no-fund
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    & npm --prefix frontend run build
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    if (-not $MakeAppx) {
        $sdk = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
        $MakeAppx = Get-ChildItem -Path "$sdk\*\x64\makeappx.exe" -File |
            Sort-Object { [version]$_.Directory.Parent.Name } -Descending |
            Select-Object -First 1 -ExpandProperty FullName
    }
    if (-not $MakeAppx) { throw 'Windows SDK에서 MakeAppx를 찾지 못했어요.' }
    & cargo build --locked --release --workspace --target x86_64-pc-windows-msvc
    if ($LASTEXITCODE) { exit $LASTEXITCODE }

    $output = Join-Path $project 'target\windows-package'
    $stage = Join-Path $output 'layout'
    $assets = Join-Path $stage 'Assets'
    [IO.Directory]::CreateDirectory($assets) | Out-Null
    Copy-Item -LiteralPath 'package/AppxManifest.xml' -Destination $stage -Force
    Copy-Item -LiteralPath 'target/x86_64-pc-windows-msvc/release/ziplit.exe', 'target/x86_64-pc-windows-msvc/release/ziplit_shell.dll' -Destination $stage -Force

    Copy-Item -LiteralPath 'package/Assets/StoreLogo.png', 'package/Assets/Square150x150Logo.png', 'package/Assets/Square44x44Logo.png' -Destination $assets -Force

    # 바탕색이 덧씌워지지 않도록 두 테마의 작업표시줄 이미지를 색인해요.
    $icons = Get-ChildItem -LiteralPath 'package/Assets' -Filter 'Square44x44Logo.targetsize-*.png'
    if (!$icons) { throw '먼저 scripts/draw-icons.py로 아이콘을 생성해 주세요.' }
    foreach ($icon in $icons) {
        foreach ($suffix in '', '_altform-unplated', '_altform-lightunplated') {
            $name = $icon.BaseName + $suffix + '.png'
            Copy-Item -LiteralPath $icon.FullName -Destination (Join-Path $assets $name) -Force
        }
    }
    $makePri = Join-Path (Split-Path -Parent $MakeAppx) 'makepri.exe'
    $config = Join-Path $output 'priconfig.xml'
    & $makePri createconfig /cf $config /dq ko-KR /o
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    & $makePri new /pr $stage /cf $config /of (Join-Path $stage 'resources.pri') /o
    if ($LASTEXITCODE) { exit $LASTEXITCODE }

    $package = Join-Path $output 'ZipLit-x64.msix'
    & $MakeAppx pack /d $stage /p $package /o
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
    Write-Output $package
} finally {
    Pop-Location
}
