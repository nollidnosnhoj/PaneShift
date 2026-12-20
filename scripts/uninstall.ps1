#Requires -Version 5.1
[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) {
    throw 'PaneShift requires Windows.'
}

$installDirectory = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs\PaneShift'
$installedExecutable = Join-Path $installDirectory 'PaneShift.exe'
$shortcutPath = Join-Path ([Environment]::GetFolderPath('Programs')) 'PaneShift.lnk'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
foreach ($process in @(Get-Process -Name PaneShift -ErrorAction SilentlyContinue)) {
    if ($process.Path -eq $installedExecutable) {
        throw 'Exit PaneShift from its tray menu before uninstalling.'
    }
}

# Leave a startup entry for a different portable copy alone.
if (Test-Path -LiteralPath $runKey) {
    $startup = Get-ItemProperty -LiteralPath $runKey
    if ($startup.PSObject.Properties.Name -contains 'PaneShift') {
        if ($startup.PaneShift -eq ('"' + $installedExecutable + '"') -or $startup.PaneShift -eq $installedExecutable) {
            Remove-ItemProperty -LiteralPath $runKey -Name PaneShift
        }
    }
}

if (Test-Path -LiteralPath $shortcutPath -PathType Leaf) {
    $shell = New-Object -ComObject WScript.Shell
    $shortcut = $shell.CreateShortcut($shortcutPath)
    if ($shortcut.TargetPath -eq $installedExecutable) {
        Remove-Item -LiteralPath $shortcutPath -Force
    }
}

# Include the in-app updater's backup. Never recursively delete this folder.
foreach ($fileName in @('PaneShift.exe', 'PaneShift.exe.previous', 'README.md', 'uninstall.ps1')) {
    $installedFile = Join-Path $installDirectory $fileName
    if (Test-Path -LiteralPath $installedFile -PathType Leaf) {
        Remove-Item -LiteralPath $installedFile -Force
    }
}
if (Test-Path -LiteralPath $installDirectory -PathType Container) {
    if (@(Get-ChildItem -LiteralPath $installDirectory -Force).Count -eq 0) {
        Remove-Item -LiteralPath $installDirectory
    }
}

Write-Host 'PaneShift uninstalled. Settings were preserved in %APPDATA%\PaneShift.'
