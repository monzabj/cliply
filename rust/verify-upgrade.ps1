# Run only on a disposable, empty Windows runner.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Requires a clean GitHub runner' }
$homeDir = Join-Path $env:LOCALAPPDATA 'Programs/Clipper'
$dataDir = Join-Path $env:APPDATA 'Clipper'
if ((Test-Path $homeDir) -or (Test-Path $dataDir)) { throw 'Profile already present' }
function Install-ClipperBuild([string]$file) {
    $proc = Start-Process -WindowStyle Hidden -FilePath (Resolve-Path $file).Path -ArgumentList '/S' -Wait -PassThru
    if ($proc.ExitCode -ne 0 -or !(Test-Path "$homeDir/Clipper.exe")) { throw "Install failed for $file" }
}
$version=(Get-Content package.json -Raw | ConvertFrom-Json).version
$old='Clipper-Setup-2.2.0.exe'
gh release download v2.2.0 -p $old -D $env:RUNNER_TEMP
if ($LASTEXITCODE) { throw 'Missing legacy installer' }
$expected = gh api repos/monzabj/cliply/releases/tags/v2.2.0 --jq '.assets[]|select(.name=="Clipper-Setup-2.2.0.exe").digest'
if ($LASTEXITCODE -or $expected -ne "sha256:$((Get-FileHash "$env:RUNNER_TEMP/$old").Hash)") { throw 'Legacy asset verification failed' }
Install-ClipperBuild "$env:RUNNER_TEMP/$old"
if (!(Test-Path "$homeDir/resources/app.asar")) { throw 'Missing classic installation' }
New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
$library=New-Item -ItemType Directory -Path "$env:RUNNER_TEMP/Clips de prueba"
@{clipsDir=$library.FullName;fps=60} | ConvertTo-Json | Set-Content "$dataDir/settings.json"
'[{"id":"clip1","fileName":"video.mp4","title":"Prueba"}]' | Set-Content "$library/index.json"
& "$PWD/node_modules/ffmpeg-static/ffmpeg.exe" -v error -f lavfi -i 'color=black:s=320x180:d=1' "$library/video.mp4"
if ($LASTEXITCODE) { throw 'Test clip creation failed' }
$paths=@("$dataDir/settings.json","$library/index.json","$library/video.mp4")
$before=(Get-FileHash -LiteralPath $paths).Hash -join ','
$previous = 'Clipper-Setup-2.3.0.exe'
gh release download v2.3.0 -p $previous -D $env:RUNNER_TEMP
if ($LASTEXITCODE -or (Get-FileHash "$env:RUNNER_TEMP/$previous").Hash -ne 'f7d54399c9b0b9131e4ece0a41df9e637be026b09441e5d9e3f854843a66033c') { throw 'Invalid native 2.3 installer' }
Install-ClipperBuild "$env:RUNNER_TEMP/$previous"
if ($before -ne ((Get-FileHash -LiteralPath $paths).Hash -join ',')) { throw '2.3 changed library or settings' }
@{clipsDir=$library.FullName;fps=30;rustInputs=$false} | ConvertTo-Json | Set-Content "$dataDir/rust-settings.json"
'{"frames":[]}' | Set-Content "$library/video.inputs.json"
New-Item -ItemType Directory -Path "$library/.originals" | Out-Null
Copy-Item "$library/video.mp4" "$library/.originals/clip1.mp4"
$paths+=@("$dataDir/rust-settings.json","$library/video.inputs.json","$library/.originals/clip1.mp4")
$before=(Get-FileHash -LiteralPath $paths).Hash -join ','
$native = 'Clipper-Setup-2.4.1.exe'
gh release download v2.4.1 -p $native -D $env:RUNNER_TEMP
if ($LASTEXITCODE -or (Get-FileHash "$env:RUNNER_TEMP/$native").Hash -ne '4cd2d996f0afdb04b327c6d3003d0170f68fa4c82c829b037e5718684fddd814') { throw 'Invalid native 2.4 installer' }
Install-ClipperBuild "$env:RUNNER_TEMP/$native"
if ($before -ne ((Get-FileHash -LiteralPath $paths).Hash -join ',')) { throw '2.4 changed library or settings' }
$classic = 'Clipper-Setup-2.4.4.exe'
gh release download v2.4.4 -p $classic -D $env:RUNNER_TEMP
if ($LASTEXITCODE -or (Get-FileHash "$env:RUNNER_TEMP/$classic").Hash -ne 'd4a4a983e28f9b1443c705ef462aab6c6db575bcf321f330911fa0c404897db2') { throw 'Invalid classic 2.4.4 installer' }
Install-ClipperBuild "$env:RUNNER_TEMP/$classic"
if ($before -ne ((Get-FileHash -LiteralPath $paths).Hash -join ',')) { throw '2.4.4 changed library or settings' }
Install-ClipperBuild "dist/Clipper-Setup-$version.exe"
if ($before -ne ((Get-FileHash -LiteralPath $paths).Hash -join ',')) { throw 'Changed library or settings' }
if (!(Test-Path "$homeDir/resources/app.asar")) { throw 'Missing original desktop UI' }
foreach ($file in 'electron/clipper_core.node', 'electron/input/InputWorker.exe', 'electron/input/ClipperHotkeys.exe', 'electron/audio/AudioWorker.exe', 'node_modules/ffmpeg-static/ffmpeg.exe') {
    if (!(Test-Path "$homeDir/resources/app.asar.unpacked/$file")) { throw "Missing $file" }
}
