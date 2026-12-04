$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

# Pin both the release and the SHA-256 published for its ZIP asset.
# https://github.com/GyanD/codexffmpeg/releases/tag/9.1
$version = '9.1'
$sha256 = 'b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd'
$filename = "ffmpeg-$version-essentials_build.zip"
$url = "https://github.com/GyanD/codexffmpeg/releases/download/$version/$filename"
$workspace = Split-Path (Split-Path $PSScriptRoot -Parent) -Parent
$directory = Join-Path $workspace ".ci-tools\ffmpeg\$version"
$archive = Join-Path $directory $filename
New-Item -ItemType Directory -Path $directory -Force | Out-Null

if (!(Test-Path -LiteralPath $archive -PathType Leaf) -or
    (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $sha256) {
    Write-Host "Downloading FFmpeg $version for integration tests..."
    $download = @{ Uri = $url; OutFile = $archive; UseBasicParsing = $true; TimeoutSec = 180 }
    if ($PSVersionTable.PSVersion.Major -ge 7) {
        $download.MaximumRetryCount = 3
        $download.RetryIntervalSec = 2
    }
    Invoke-WebRequest @download
}

if ((Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ne $sha256) {
    throw "FFmpeg archive SHA-256 mismatch: $archive"
}
Expand-Archive -LiteralPath $archive -DestinationPath $directory -Force
$ffmpeg = Join-Path $directory "ffmpeg-$version-essentials_build\bin\ffmpeg.exe"
if (!(Test-Path -LiteralPath $ffmpeg -PathType Leaf)) {
    throw "FFmpeg executable was not found after extraction: $ffmpeg"
}

$encoders = & $ffmpeg -hide_banner -encoders
if ($LASTEXITCODE -ne 0 -or !($encoders -match '\blibvorbis\b')) {
    throw 'The downloaded FFmpeg cannot provide the required libvorbis encoder.'
}

$env:YUNYUN_TEST_FFMPEG = $ffmpeg
if ($env:GITHUB_ENV) {
    Add-Content -LiteralPath $env:GITHUB_ENV -Value "YUNYUN_TEST_FFMPEG=$ffmpeg" -Encoding utf8
}
Write-Host "Integration tests will use: $ffmpeg"
