$projectRoot = Split-Path -Parent $PSScriptRoot
$env:RUSTUP_HOME = Join-Path $projectRoot '.dev/rustup'
$env:CARGO_HOME = Join-Path $projectRoot '.dev/cargo'
$env:CARGO_TARGET_DIR = Join-Path $projectRoot 'target'
$env:TEMP = Join-Path $projectRoot '.dev/temp'
$env:TMP = $env:TEMP
$cargoBin = Join-Path $env:CARGO_HOME 'bin'
if (($env:Path -split ';') -notcontains $cargoBin) {
    $env:Path = "$cargoBin;$env:Path"
}
New-Item -ItemType Directory -Force $env:TEMP | Out-Null
