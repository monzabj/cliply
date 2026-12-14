# PowerShell 7, Windows x64
param([string]$FFmpegDir = "node_modules/ffmpeg-static")
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
$version = (Get-Content package.json -Raw | ConvertFrom-Json).version
if ($version -notmatch '^\d+\.\d+\.\d+-beta\.\d+$') { throw "Expected a beta version" }
if (!(Get-Content rust/Cargo.toml).Contains("version = ""$version""")) { throw "Cargo version mismatch" }
if ((Get-FileHash "$FFmpegDir/ffmpeg.exe").Hash -ne '04E1307997530F9CF2FE35CBA2CA7E8875CA91DA02F89D6C7243DF819C94AD00') {
    throw 'Unexpected FFmpeg build. Expected the win32-x64 b6.1.1 binary.'
}
$bin = (New-Item -ItemType Directory -Force -Path rust/target/release).FullName
Copy-Item -LiteralPath "$FFmpegDir/ffmpeg.exe" -Destination $bin -Force
$env:PATH = "$bin;$env:PATH"
cargo test --release --locked --manifest-path rust/Cargo.toml
if ($LASTEXITCODE) { throw "Native tests failed" }
cargo build --release --locked --manifest-path rust/Cargo.toml
if ($LASTEXITCODE) { throw "Native build failed" }
$name = "Clipper-Rust-$version-win-x64"
New-Item -ItemType Directory -Force -Path dist | Out-Null
$files = @("$bin/Clipper.exe","$bin/ffmpeg.exe","$FFmpegDir/ffmpeg.exe.LICENSE","$FFmpegDir/ffmpeg.exe.README","rust/README.md")
Compress-Archive -LiteralPath $files -DestinationPath "dist/$name.zip" -Force
Get-FileHash "dist/$name.zip"
