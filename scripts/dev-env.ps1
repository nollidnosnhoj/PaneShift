# Dot-source this file to use the optional project-local toolchain.
$taskRoot = Split-Path -Parent $PSScriptRoot
if (Test-Path -LiteralPath "$taskRoot\.tools\cargo\bin\cargo.exe") {
    $env:RUSTUP_HOME = Join-Path $taskRoot '.tools\rustup'
    $env:CARGO_HOME = Join-Path $taskRoot '.tools\cargo'
    $env:PATH = "$env:CARGO_HOME\bin;$env:PATH"
}
