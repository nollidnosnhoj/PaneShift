$ErrorActionPreference = 'Stop'
$packageRoot = Split-Path -Parent $PSScriptRoot
$packageDist = Join-Path $packageRoot 'dist'
if (-not (Test-Path -LiteralPath "$packageDist\PaneShift.exe")) {
    throw 'Run scripts\build.ps1 first.'
}
Copy-Item -LiteralPath "$packageRoot\README.md", "$packageRoot\VALIDATION.md" -Destination $packageDist
Copy-Item -LiteralPath "$PSScriptRoot\install.ps1", "$PSScriptRoot\uninstall.ps1" -Destination $packageDist
$hash = (Get-FileHash -LiteralPath "$packageDist\PaneShift.exe" -Algorithm SHA256).Hash
Set-Content -LiteralPath "$packageDist\SHA256SUMS.txt" -Value "$hash  PaneShift.exe" -Encoding utf8

function Write-Archive([string]$ArchivePath, [string]$BasePath, [System.IO.FileInfo[]]$Files) {
    $stream = [System.IO.File]::Open($ArchivePath, [System.IO.FileMode]::Create)
    $archive = [System.IO.Compression.ZipArchive]::new($stream, [System.IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($file in $Files) {
            $entry = [System.IO.Path]::GetRelativePath($BasePath, $file.FullName).Replace('\', '/')
            [System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $file.FullName, $entry) | Out-Null
        }
    } finally {
        $archive.Dispose()
        $stream.Dispose()
    }
}

$sourceFiles = @(
    Get-Item -LiteralPath "$packageRoot\Cargo.toml", "$packageRoot\Cargo.lock", "$packageRoot\build.rs", "$packageRoot\app.manifest", "$packageRoot\.gitignore", "$packageRoot\README.md", "$packageRoot\VALIDATION.md"
    Get-ChildItem -LiteralPath "$packageRoot\src", "$packageRoot\scripts", "$packageRoot\.cargo" -File -Recurse
)
Write-Archive "$packageDist\PaneShift-source.zip" $packageRoot $sourceFiles
$portableFiles = Get-Item -LiteralPath "$packageDist\PaneShift.exe", "$packageDist\native-probe.exe", "$packageDist\README.md", "$packageDist\VALIDATION.md", "$packageDist\SHA256SUMS.txt", "$packageDist\install.ps1", "$packageDist\uninstall.ps1"
Write-Archive "$packageDist\PaneShift-portable.zip" $packageDist $portableFiles
$setup = "$packageDist\PaneShift-Setup.exe"
Copy-Item -LiteralPath "$packageRoot\target\x86_64-pc-windows-msvc\release\setup.exe" -Destination $setup -Force
$stream = [IO.File]::Open($setup, [IO.FileMode]::Append)
try {
    $payload = [IO.File]::OpenRead("$packageDist\PaneShift-portable.zip")
    try { $payload.CopyTo($stream) } finally { $payload.Dispose() }
} finally {
    $stream.Dispose()
}
$archives = Get-Item -LiteralPath "$packageDist\PaneShift-source.zip", "$packageDist\PaneShift-portable.zip", $setup
$archives | ForEach-Object {
    $digest = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash
    "$digest  $($_.Name)"
} | Set-Content -LiteralPath "$packageDist\SHA256SUMS-zips.txt" -Encoding ascii
$archives | Select-Object Name, Length
