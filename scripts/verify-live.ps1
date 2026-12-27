# Opt-in integration test. Never import, launch, or terminate a developer's distros.
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'Disposable hosted Windows runner required'
}
if (Get-Process wslplane,vmmem* -ErrorAction Ignore) { throw 'Expected an idle Windows runner' }
$env:WSL_UTF8 = '1'
if (!$env:PACKAGE_SHA) { $env:PACKAGE_SHA = $env:GITHUB_SHA }
Write-Host "Testing $env:PACKAGE_SHA on $env:ImageOS $env:ImageVersion ($([Environment]::OSVersion.Version))"
wsl.exe --version
if (Get-Command wslc.exe -ErrorAction Ignore) {
    wslc.exe --version
    wslc.exe system session enter --help
} else { Write-Warning 'wslc.exe unavailable' }
$base = (New-Item -ItemType Directory -Path "$env:RUNNER_TEMP\PlaneLive").FullName
$archive = "$base\root.tar.gz"
Invoke-WebRequest 'https://dl-cdn.alpinelinux.org/alpine/v3.22/releases/x86_64/alpine-minirootfs-3.22.2-x86_64.tar.gz' -OutFile $archive
if ((Get-FileHash $archive).Hash -ne '412454ed98025ad9cd910d13f3d448b184e81502baa83180e89f98d0f13674be') { throw 'Bad Alpine image digest' }
# Add the automount setting before first boot. Keep Linux symlinks inside the tar.
@'
import io, sys, tarfile
with tarfile.open(sys.argv[1]) as src, tarfile.open(sys.argv[2], 'w') as dst:
    for member in src:
        if member.name.lstrip('./') != 'etc/wsl.conf':
            dst.addfile(member, src.extractfile(member) if member.isfile() else None)
    data = b'[automount]\nenabled=false\n[interop]\nappendWindowsPath=false\n'
    entry = tarfile.TarInfo('etc/wsl.conf')
    entry.size = len(data)
    dst.addfile(entry, io.BytesIO(data))
'@ | python - $archive "$base\root.tar"
if ($LASTEXITCODE) { throw 'Could not prepare test filesystem' }
$created = @()
try {
    $name = 'PlaneFirst'
    wsl.exe --import $name "$base\$name" "$base\root.tar" --version 2
    if ($LASTEXITCODE) { throw 'WSL2 import failed' }
    $created += $name
    wsl.exe -d $name --cd / --exec sh -ec 'uname -r; ! command -v python3 && ! command -v python && ! grep -q " /mnt/c " /proc/mounts'
    if ($LASTEXITCODE) { throw 'Test guest must be Python-free with Windows automount disabled' }
    wsl.exe --list --verbose
} finally {
    foreach ($name in $created) { wsl.exe --unregister $name }
}

if (Get-Command wslc.exe -ErrorAction Ignore) {
    wslc.exe import "$base\root.tar" planeprobe:latest
    wslc.exe system info --format json
    Get-Process vmmem* | Select-Object ProcessName,Id | Format-Table
    wslc.exe run --name testprobe -d planeprobe:latest /bin/sh -c 'echo probe; exec sleep 300'
    wslc.exe system info --format json
    Get-Process vmmem* | Select-Object ProcessName,Id | Format-Table
    wslc.exe container list --all --no-trunc --format json
    wslc.exe container stats --no-trunc --format json
}
