#Requires -Version 5.1
[CmdletBinding()]
param([switch]$DesktopShortcut, [switch]$FromSetup)

$ErrorActionPreference = 'Stop'
if ($FromSetup) { [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false) }
if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) {
    throw 'PaneShift requires Windows.'
}

# Support both the source checkout and an extracted portable package.
$payloadDirectory = $PSScriptRoot
if (-not (Test-Path -LiteralPath (Join-Path $payloadDirectory 'PaneShift.exe') -PathType Leaf)) {
    $payloadDirectory = Join-Path (Split-Path -Parent $PSScriptRoot) 'dist'
}
$sourceExecutable = Join-Path $payloadDirectory 'PaneShift.exe'
$sourceReadme = Join-Path $payloadDirectory 'README.md'
$sourceUninstaller = Join-Path $PSScriptRoot 'uninstall.ps1'
foreach ($sourceFile in @($sourceExecutable, $sourceReadme, $sourceUninstaller)) {
    if (-not (Test-Path -LiteralPath $sourceFile -PathType Leaf)) {
        throw "Missing $sourceFile. Build with scripts\build.ps1 or extract the complete portable ZIP first."
    }
}

$installDirectory = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs\PaneShift'
$installedExecutable = Join-Path $installDirectory 'PaneShift.exe'
$shortcutPath = Join-Path ([Environment]::GetFolderPath('Programs')) 'PaneShift.lnk'
$links = @($shortcutPath)
if ($DesktopShortcut) {
    $links += Join-Path ([Environment]::GetFolderPath('DesktopDirectory')) 'PaneShift.lnk'
}
$shell = New-Object -ComObject WScript.Shell
foreach ($link in $links) {
    if ((Test-Path -LiteralPath $link) -and $shell.CreateShortcut($link).TargetPath -ne $installedExecutable) {
        throw "A different shortcut already exists at $link. Rename it before installing."
    }
}
foreach ($process in @(Get-Process -Name PaneShift -ErrorAction SilentlyContinue)) {
    if ($process.Path -eq $installedExecutable) {
        throw 'Exit PaneShift from its tray menu before installing or updating.'
    }
}

New-Item -ItemType Directory -Path $installDirectory -Force | Out-Null
foreach ($sourceFile in @($sourceExecutable, $sourceReadme, $sourceUninstaller)) {
    $destination = Join-Path $installDirectory (Split-Path -Leaf $sourceFile)
    if ([IO.Path]::GetFullPath($sourceFile) -ne [IO.Path]::GetFullPath($destination)) {
        # Stage on the destination volume so a failed copy cannot truncate
        # a working application or its uninstaller during an upgrade.
        $staged = Join-Path $installDirectory ([IO.Path]::GetRandomFileName())
        try {
            [IO.File]::Copy($sourceFile, $staged)
            if ([IO.File]::Exists($destination)) {
                [IO.File]::Replace($staged, $destination, [NullString]::Value)
            } else {
                [IO.File]::Move($staged, $destination)
            }
        } finally {
            if ([IO.File]::Exists($staged)) { [IO.File]::Delete($staged) }
        }
    }
}

$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\PaneShift'
$powershell = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
$uninstall = Join-Path $installDirectory 'uninstall.ps1'
if (!(Test-Path -LiteralPath $key)) {
    New-Item -Path $key -Force | Out-Null
}
$properties = @{
    DisplayName = 'PaneShift'
    DisplayIcon = "$installedExecutable,0"
    InstallLocation = $installDirectory
    UninstallString = "`"$powershell`" -NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File `"$uninstall`" -Interactive"
    NoModify = 1
    NoRepair = 1
}
foreach ($property in $properties.GetEnumerator()) {
    New-ItemProperty -LiteralPath $key -Name $property.Key -Value $property.Value -Force | Out-Null
}
foreach ($link in $links) {
    $shortcut = $shell.CreateShortcut($link)
    $shortcut.TargetPath = $installedExecutable
    $shortcut.WorkingDirectory = $installDirectory
    $shortcut.Description = 'PaneShift window manager'
    $shortcut.IconLocation = "$installedExecutable,0"
    $shortcut.Save()
}

if ($FromSetup) {
    [Console]::WriteLine($installedExecutable)
    return
}
Write-Host "Installed PaneShift to $installDirectory. Launch PaneShift from the Start menu."
Write-Host 'Settings and login startup preferences were preserved. Enable or refresh Start at login in Settings if needed.'
