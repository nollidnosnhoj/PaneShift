#Requires -Version 5.1
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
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
foreach ($process in @(Get-Process -Name PaneShift -ErrorAction SilentlyContinue)) {
    if ($process.Path -eq $installedExecutable) {
        throw 'Exit PaneShift from its tray menu before installing or updating.'
    }
}

New-Item -ItemType Directory -Path $installDirectory -Force | Out-Null
foreach ($sourceFile in @($sourceExecutable, $sourceReadme, $sourceUninstaller)) {
    $destination = Join-Path $installDirectory (Split-Path -Leaf $sourceFile)
    if ([IO.Path]::GetFullPath($sourceFile) -ne [IO.Path]::GetFullPath($destination)) {
        Copy-Item -LiteralPath $sourceFile -Destination $destination -Force
    }
}

$shell = New-Object -ComObject WScript.Shell
$shortcut = $shell.CreateShortcut($shortcutPath)
$shortcut.TargetPath = $installedExecutable
$shortcut.WorkingDirectory = $installDirectory
$shortcut.Description = 'PaneShift window manager'
$shortcut.IconLocation = "$installedExecutable,0"
$shortcut.Save()

Write-Host "Installed PaneShift to $installDirectory. Launch PaneShift from the Start menu."
Write-Host 'Settings and login startup preferences were preserved. Enable or refresh Start at login in Settings if needed.'
