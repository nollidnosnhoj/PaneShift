#Requires -Version 5.1
[CmdletBinding()]
param([switch]$Interactive)

$ErrorActionPreference = 'Stop'
trap {
    if (!$Interactive) { throw $_ }
    (New-Object -ComObject WScript.Shell).Popup($_.Exception.Message, 0, 'PaneShift Uninstall', 16) | Out-Null
    exit 1
}
if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) {
    throw 'PaneShift requires Windows.'
}

$installDirectory = Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs\PaneShift'
$installedExecutable = Join-Path $installDirectory 'PaneShift.exe'
$shortcutPath = Join-Path ([Environment]::GetFolderPath('Programs')) 'PaneShift.lnk'
$desktopPath = Join-Path ([Environment]::GetFolderPath('DesktopDirectory')) 'PaneShift.lnk'
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\PaneShift'
$shell = New-Object -ComObject WScript.Shell
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
foreach ($process in @(Get-Process -Name PaneShift -ErrorAction SilentlyContinue)) {
    if ($process.Path -eq $installedExecutable) {
        throw 'Exit PaneShift from its tray menu before uninstalling.'
    }
}

if ($Interactive -and $shell.Popup('Remove PaneShift? Your settings and logs will be kept.', 0, 'PaneShift Uninstall', 292) -ne 6) {
    return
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

foreach ($link in @($shortcutPath, $desktopPath)) {
    if ((Test-Path -LiteralPath $link -PathType Leaf) -and $shell.CreateShortcut($link).TargetPath -eq $installedExecutable) {
        Remove-Item -LiteralPath $link -Force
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

if ((Test-Path -LiteralPath $key) -and (Get-ItemProperty -LiteralPath $key).InstallLocation -eq $installDirectory) {
    Remove-Item -LiteralPath $key -Force
}
Write-Host 'PaneShift uninstalled. Settings were preserved in %APPDATA%\PaneShift.'
