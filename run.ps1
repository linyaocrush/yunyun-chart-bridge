param([switch]$BuildOnly, [switch]$Test)

$ErrorActionPreference = 'Stop'
$env:CARGO_HOME = Join-Path $PSScriptRoot '.cargo-home'
$env:CARGO_TARGET_DIR = Join-Path $PSScriptRoot 'target'
Push-Location $PSScriptRoot
try {
    if ($Test) {
        cargo test --locked --release
    } elseif ($BuildOnly) {
        cargo build --locked --release
    } else {
        cargo run --locked --release
    }
    exit $LASTEXITCODE
} finally {
    Pop-Location
}
