#Requires -Version 5.1
# Run in Windows PowerShell on an interactive desktop after packaging.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.IO.Compression.FileSystem
Add-Type 'public static class SetupButton {
    [System.Runtime.InteropServices.DllImport("user32.dll")]
    public static extern bool PostMessageW(System.IntPtr hwnd, uint msg, System.IntPtr w, System.IntPtr l);
    [System.Runtime.InteropServices.DllImport("user32.dll")]
    public static extern System.IntPtr GetDlgItem(System.IntPtr hwnd, int id);
}'
$root = Split-Path -Parent $PSScriptRoot
$id = [guid]::NewGuid().ToString('N')
$sandbox = Join-Path $root "target\setup test $id"
$key = "HKCU:\Software\PaneShiftTest-$id"
$package = "$sandbox\payload"
$app = "$sandbox\Programs\PaneShift\PaneShift.exe"
$setup = "$sandbox\Setup.exe"

function Find-Control($process, $name) {
    $deadline = [DateTime]::Now.AddSeconds(15)
    do {
        $process.Refresh()
        if ($process.HasExited) { throw "Setup exited before $name" }
        if ($process.MainWindowHandle -ne [IntPtr]::Zero) {
            $window = [Windows.Automation.AutomationElement]::FromHandle($process.MainWindowHandle)
            $controls = $window.FindAll([Windows.Automation.TreeScope]::Descendants, [Windows.Automation.Condition]::TrueCondition)
            foreach ($control in $controls) {
                if ($control.Current.Name -eq $name) { return $control }
            }
        }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::Now -lt $deadline)
    throw "Missing $name. Found: $($controls | ForEach-Object { $_.Current.ControlType.ProgrammaticName + ':' + $_.Current.Name })"
}

function Click($process, $name) {
    # Native TaskDialog buttons can appear as panes without InvokePattern.
    $handle = (Find-Control $process $name).Current.NativeWindowHandle
    if (!$handle -or ![SetupButton]::PostMessageW($handle, 0xF5, 0, 0)) { throw "Cannot click $name" }
}

function Toggle($process, $name, $expected) {
    $pattern = (Find-Control $process $name).GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern)
    if ($pattern.Current.ToggleState.ToString() -ne $expected) { throw "Unexpected default for $name" }
    $pattern.Toggle()
}

try {
    New-Item -ItemType Directory -Path "$sandbox\Menu", "$sandbox\Desktop", $key | Out-Null
    [IO.Compression.ZipFile]::ExtractToDirectory("$root\dist\PaneShift-portable.zip", $package)
    # Substitute test-owned paths in a private payload. Do not provide production
    # setup with a switch to redirect the uninstall target or registry keys.
    foreach ($script in 'install.ps1', 'uninstall.ps1') {
        $path = "$package\$script"
        $text = [IO.File]::ReadAllText($path)
        $text = $text.Replace("[Environment]::GetFolderPath('LocalApplicationData')", '$env:PaneShiftSandbox')
        $text = $text.Replace("[Environment]::GetFolderPath('Programs')", '"$env:PaneShiftSandbox\Menu"')
        $text = $text.Replace("[Environment]::GetFolderPath('DesktopDirectory')", '"$env:PaneShiftSandbox\Desktop"')
        $text = $text.Replace('HKCU:\Software\Microsoft\Windows\CurrentVersion', $key)
        if ($text -match 'GetFolderPath|HKCU:\\Software\\Microsoft') { throw 'Unredirected Windows path' }
        [IO.File]::WriteAllText($path, $text)
    }
    $env:PaneShiftSandbox = $sandbox
    [IO.Compression.ZipFile]::CreateFromDirectory($package, "$sandbox\test.zip")
    Copy-Item "$root\target\x86_64-pc-windows-msvc\release\setup.exe" $setup
    $stream = [IO.File]::Open($setup, 'Append')
    try {
        $bytes = [IO.File]::ReadAllBytes("$sandbox\test.zip")
        $stream.Write($bytes, 0, $bytes.Length)
    } finally { $stream.Dispose() }
    foreach ($action in 'Cancel', 'Install', 'Upgrade') {
        $program = if ($action -eq 'Cancel') { "$root\dist\PaneShift-Setup.exe" } else { $setup }
        $process = Start-Process $program -PassThru
        if ($action -eq 'Cancel') {
            Click $process 'Cancel'
        } else {
            if ($action -eq 'Install') { Toggle $process 'Create a desktop shortcut' 'Off' }
            Click $process 'Install'
            # Wait for Finish, then uncheck Launch via TDM_CLICK_VERIFICATION.
            # UI Automation can lose the DirectUI checkbox across dialog changes.
            $null = Find-Control $process 'Finish'
            if (![SetupButton]::PostMessageW($process.MainWindowHandle, 1137, 0, 0)) { throw 'Cannot clear Launch' }
            Click $process 'Finish'
        }
        if (!$process.WaitForExit(5000) -or $process.ExitCode) { throw "$action failed" }
        if ($action -eq 'Cancel') {
            if (Test-Path $app) { throw 'Cancel installed the app' }
            continue
        }
        if ((Get-FileHash $app).Hash -ne (Get-FileHash "$root\dist\PaneShift.exe").Hash) { throw 'Wrong app' }
        $shell = New-Object -ComObject WScript.Shell
        foreach ($folder in 'Desktop', 'Menu') {
            if ($shell.CreateShortcut("$sandbox\$folder\PaneShift.lnk").TargetPath -ne $app) { throw "Missing $folder shortcut" }
        }
        $registration = Get-ItemProperty "$key\Uninstall\PaneShift"
        if ($registration.UninstallString -notlike '*uninstall.ps1" -Interactive') { throw 'Missing uninstaller' }
    }
    New-Item "$key\Run" | Out-Null
    New-ItemProperty "$key\Run" -Name PaneShift -Value 'portable.exe' | Out-Null
    Copy-Item $app "$app.previous"
    $folder = Split-Path $app
    Set-Content "$folder\other.txt" 'keep'
    if ($registration.UninstallString -notmatch '^"([^"]+)" (.*)$') { throw 'Invalid uninstall command' }
    $process = Start-Process -FilePath $Matches[1] -ArgumentList $Matches[2] -PassThru
    $deadline = [DateTime]::Now.AddSeconds(10)
    do {
        Start-Sleep -Milliseconds 100
        $process.Refresh()
        if ($process.HasExited) { throw 'No uninstall confirmation' }
        $yes = [SetupButton]::GetDlgItem($process.MainWindowHandle, 6)
    } while ($yes -eq [IntPtr]::Zero -and [DateTime]::Now -lt $deadline)
    if ($yes -eq [IntPtr]::Zero -or ![SetupButton]::PostMessageW($yes, 0xF5, 0, 0)) { throw 'Cannot confirm uninstall' }
    if (!$process.WaitForExit(5000) -or $process.ExitCode) { throw 'Uninstall failed' }
    foreach ($item in $app, "$app.previous", "$key\Uninstall\PaneShift", "$sandbox\Menu\PaneShift.lnk", "$sandbox\Desktop\PaneShift.lnk") {
        if (Test-Path $item) { throw "Left behind: $item" }
    }
    if (!(Test-Path "$folder\other.txt") -or (Get-ItemProperty "$key\Run").PaneShift -ne 'portable.exe') { throw 'Unrelated data changed' }
    Write-Host 'Isolated setup checks passed.'
} finally {
    if ($process -and !$process.HasExited) { $process.Kill() }
    Remove-Item Env:PaneShiftSandbox -ErrorAction SilentlyContinue
    Remove-Item -LiteralPath $key, $sandbox -Recurse -Force -ErrorAction SilentlyContinue
}
