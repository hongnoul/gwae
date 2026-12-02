$ErrorActionPreference = 'Stop'

$Repo = 'hongnoul/gwae'

$script:LogoRow = 0
function Get-Gutter {
    $script:LogoRow++
    switch (($script:LogoRow - 1) % 5 + 1) {
        1 { '  ▄▄▄▄ ▄ ▄' }
        2 { '   ▄ █ █▄█' }
        3 { '   █ █ █ █' }
        4 { '   █ ▀ █ █' }
        5 { '  ▀▀▀▀ ▀ ▀' }
    }
}

function Say([string]$Message) {
    $g = Get-Gutter
    Write-Host "$g   > " -NoNewline
    Write-Host $Message
}

function Ok([string]$Message) {
    $g = Get-Gutter
    Write-Host "$g   " -NoNewline
    Write-Host '>' -ForegroundColor Green -NoNewline
    Write-Host " $Message"
}

function Fail([string]$Message) {
    $g = Get-Gutter
    Write-Host "$g   > $Message" -ForegroundColor Red
    while ($script:LogoRow % 5 -ne 0) {
        Write-Host (Get-Gutter)
    }
    throw "gwae install failed: $Message"
}

Write-Host ''

$arch = if ([System.Environment]::Is64BitOperatingSystem) {
    $procArch = $env:PROCESSOR_ARCHITECTURE
    if ($procArch -eq 'ARM64') { 'aarch64' } else { 'x86_64' }
} else {
    Fail 'gwae requires 64-bit Windows'
}
if ($arch -eq 'aarch64') {
    $arch = 'x86_64'
}
Ok "detected windows/$arch"
$target = "$arch-pc-windows-msvc"
$artifact = "gwae-$target"

if ($env:GWAE_INSTALL_DIR) {
    $installDir = $env:GWAE_INSTALL_DIR
} else {
    $installDir = Join-Path $env:LOCALAPPDATA 'gwae\bin'
}

$url = "https://github.com/$Repo/releases/latest/download/$artifact.zip"
$tmp = Join-Path ([System.IO.Path]::GetTempPath()) "gwae-install-$PID"
New-Item -ItemType Directory -Force -Path $tmp | Out-Null
try {
    Say 'downloading latest release...'
    $zipPath = Join-Path $tmp 'pkg.zip'
    try {
        Invoke-WebRequest -Uri $url -OutFile $zipPath -UseBasicParsing
    } catch {
        Fail "download failed: $url"
    }

    $shaPath = Join-Path $tmp 'pkg.sha256'
    try {
        Invoke-WebRequest -Uri "$url.sha256" -OutFile $shaPath -UseBasicParsing
    } catch {
        Fail "could not fetch $artifact.zip.sha256; refusing to install without verification"
    }
    $expected = ((Get-Content $shaPath -Raw).Trim() -split '\s+')[0].ToLowerInvariant()
    $actual = (Get-FileHash -Algorithm SHA256 -Path $zipPath).Hash.ToLowerInvariant()
    if ($expected -ne $actual) { Fail 'checksum verification failed' }
    Ok 'checksum verified'

    Expand-Archive -Path $zipPath -DestinationPath $tmp -Force
    $exeSrc = Join-Path $tmp 'gwae.exe'
    if (-not (Test-Path $exeSrc)) { Fail 'archive did not contain gwae.exe' }
    New-Item -ItemType Directory -Force -Path $installDir | Out-Null
    $staged = Join-Path $installDir "gwae.new.$PID.exe"
    Copy-Item $exeSrc $staged -Force
    $dest = Join-Path $installDir 'gwae.exe'
    Move-Item $staged $dest -Force

    $version = $null
    try { $version = (& $dest --version 2>&1 | Select-Object -First 1) } catch {}
    if (-not $version) { Fail "installed binary at $dest does not run on this machine" }
    $versionNum = ($version -split '\s+')[-1]
    Ok "installed $versionNum to $dest"

    $stateDir = Join-Path $env:LOCALAPPDATA 'gwae\state'
    New-Item -ItemType Directory -Force -Path $stateDir | Out-Null
    @"
source = "install.ps1"
dir = "$($installDir -replace '\\', '\\')"
version = "$versionNum"
"@ | Set-Content -Path (Join-Path $stateDir 'install.toml') -Encoding UTF8

    $userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
    $onPath = ($userPath -split ';' | Where-Object { $_ -eq $installDir }).Count -gt 0
    if (-not $onPath) {
        if ($env:GWAE_NO_MODIFY_PATH) {
            Say "$installDir is not on your PATH. Add it in Settings > System > About > Advanced system settings > Environment Variables."
        } else {
            $newPath = if ($userPath) { "$installDir;$userPath" } else { $installDir }
            [Environment]::SetEnvironmentVariable('Path', $newPath, 'User')
            Ok "added $installDir to your user PATH (fresh terminals pick it up automatically)"
        }
    }
    if (($env:Path -split ';' | Where-Object { $_ -eq $installDir }).Count -eq 0) {
        $env:Path = "$installDir;$env:Path"
    }

    Ok 'ready. run gwae to get started.'
    Write-Host ''
} finally {
    Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
}
