$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\dev-env.ps1"
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    cargo fmt --check
    if ($LASTEXITCODE) { throw 'Formatting check failed' }
    cargo clippy --all-targets --locked -- -D warnings
    if ($LASTEXITCODE) { throw 'Clippy failed' }
    cargo test --locked
    if ($LASTEXITCODE) { throw 'Tests failed' }
    cargo build --release --locked
    if ($LASTEXITCODE) { throw 'Release build failed' }
    New-Item -ItemType Directory -Force dist | Out-Null
    Copy-Item -LiteralPath target\x86_64-pc-windows-msvc\release\paneshift.exe -Destination dist\PaneShift.exe
    # GPUI links a default application manifest. Replace that resource after
    # linking to retain PaneShift's identity and long-path support in dist.
    $mt = (Get-Command mt.exe -ErrorAction SilentlyContinue).Source
    if (-not $mt) {
        $kits = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots').KitsRoot10
        $mt = Get-ChildItem -Path "$kits\bin\10.*\x64\mt.exe" -File |
            Sort-Object { [version]$_.Directory.Parent.Name } -Descending |
            Select-Object -First 1 -ExpandProperty FullName
    }
    if (-not $mt) { throw 'The Windows SDK manifest tool (mt.exe) was not found.' }
    & $mt -nologo -manifest app.manifest '-outputresource:dist\PaneShift.exe;#1'
    if ($LASTEXITCODE) { throw 'Embedding the PaneShift manifest failed' }
    Copy-Item -LiteralPath target\x86_64-pc-windows-msvc\release\native-probe.exe -Destination dist\native-probe.exe
    Copy-Item -LiteralPath README.md, VALIDATION.md -Destination dist
    Copy-Item -LiteralPath scripts\install.ps1, scripts\uninstall.ps1 -Destination dist
    Get-Item -LiteralPath dist\PaneShift.exe | Select-Object Name, Length
    Get-FileHash -LiteralPath dist\PaneShift.exe -Algorithm SHA256
} finally {
    Pop-Location
}
