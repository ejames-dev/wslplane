# Opt-in integration test. Never import, launch, or terminate a developer's distros.
param([ValidateSet('guests','containers','ubuntu','sessions')]$Scenario, [long]$Handle, [int]$AppId)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'Disposable hosted Windows runner required'
}
if (Get-Process vmmem* -ErrorAction Ignore) { throw 'Expected an idle Windows runner' }
$env:WSL_UTF8 = '1'
if (!$env:PACKAGE_SHA) { $env:PACKAGE_SHA = $env:GITHUB_SHA }
Write-Host "Testing $env:PACKAGE_SHA on $env:ImageOS $env:ImageVersion ($([Environment]::OSVersion.Version))"
wsl.exe --version
if (Get-Command wslc.exe -ErrorAction Ignore) {
    wslc.exe --version
    if ($LASTEXITCODE) { throw 'Cannot get CLI version' }
} else { throw 'wslc.exe unavailable' }
$base = (New-Item -ItemType Directory -Path "$env:RUNNER_TEMP\PlaneLive").FullName
$archive = "$base\root.tar.gz"
if ($Scenario -eq 'ubuntu') {
    $url = 'https://cdimage.ubuntu.com/ubuntu-base/releases/24.04/release/ubuntu-base-24.04.5-base-amd64.tar.gz'
    $digest = 'e77b6f10c2590cef872b33ee9f635a0e3fd1f57fb074c0e52b5c7f56147a0c86'
} else {
    $url = 'https://dl-cdn.alpinelinux.org/alpine/v3.22/releases/x86_64/alpine-minirootfs-3.22.2-x86_64.tar.gz'
    $digest = '412454ed98025ad9cd910d13f3d448b184e81502baa83180e89f98d0f13674be'
}
Invoke-WebRequest $url -OutFile $archive
if ((Get-FileHash $archive).Hash -ne $digest) { throw 'Bad rootfs digest' }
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
function Trace-Guests($label) {
    $running = @(wsl.exe --list --running --quiet)
    $calls = CliStarts 'wsl.exe'
    Write-Host "Guest observation $label ($calls app CLI starts): $($running -join ', ')"
}
function Dashboard($check) {
    Write-Host "Checking: $check"
    powershell.exe -NoProfile -NonInteractive -File "$PSScriptRoot/verify-dashboard.ps1" -Handle $Handle -Live $check
    if ($LASTEXITCODE) { throw "Dashboard check failed: $check" }
    Write-Host "PASS: $check"
}
function CliStarts($exe, [long]$since = 0) {
    @(Get-Event -SourceIdentifier WslStarts -ErrorAction Ignore | Where-Object {
        $_.SourceEventArgs.NewEvent.ParentProcessID -eq $AppId -and
        $_.SourceEventArgs.NewEvent.ProcessName -eq $exe -and
        [long]$_.SourceEventArgs.NewEvent.TIME_CREATED -ge $since
    }).Count
}
if ($Scenario -eq 'ubuntu') {
    $name = 'PlaneUbuntu'
    $standby = 'PlaneStandby'
    # Hosted probes may start the default distro. Never make the disk under
    # test the default and take the offline measurements before its first boot.
    wsl.exe --import $standby "$base\$standby" "$base\root.tar" --version 2
    if ($LASTEXITCODE) { throw 'Cannot import standby fixture' }
    $imported = $false
    try {
        wsl.exe --set-default $standby
        if ($LASTEXITCODE) { throw 'Cannot select standby fixture' }
        wsl.exe --import $name "$base\$name" "$base\root.tar" --version 2
        if ($LASTEXITCODE) { throw 'Cannot import Ubuntu fixture' }
        $imported = $true
        $path = "$base\$name\ext4.vhdx"
        $deadline = [DateTime]::UtcNow.AddSeconds(180)
        do {
            if ([DateTime]::UtcNow -ge $deadline) {
                Trace-Guests 'waiting for Ubuntu disk'
                throw 'Ubuntu disk could not be opened for exclusive reading'
            }
            Start-Sleep 3
            try {
                $lock = [IO.File]::Open($path,'Open','Read','None')
            } catch [IO.IOException] {
                $lock = $null
                # Import can leave the disk attached to the shared VM until
                # idle. A runner probe can keep our standby fixture running.
                if (Get-Process vmmemWSL -ErrorAction Ignore) {
                    $running = @(wsl.exe --list --running --quiet | ForEach-Object { $_.Trim() })
                    if ($LASTEXITCODE -or $running -contains $name) { throw 'Unexpected offline fixture state' }
                    if ($running -contains $standby) {
                        Write-Host 'Stopping disposable standby to allow VM idle'
                        wsl.exe --terminate $standby
                        if ($LASTEXITCODE) { throw 'Cannot stop standby fixture' }
                    }
                }
            }
        } until ($lock)
        try {
            $before = (Get-FileHash -InputStream $lock).Hash
            Dashboard 'ubuntu-locked'
        } finally { $lock.Dispose() }
        Dashboard 'ubuntu-offline'
        if ((Get-FileHash $path).Hash -ne $before) { throw 'Offline VHDX changed during refresh' }
        Write-Host 'PASS: offline VHDX content unchanged'
        $keeper = Start-Process wsl.exe -ArgumentList "-d $name --cd / --exec sleep 480" -PassThru
        wsl.exe -d $name --cd / --exec sh -ec '. /etc/os-release; test "$ID" = ubuntu; echo "$PRETTY_NAME"; df -B1 /'
        if ($LASTEXITCODE -or $keeper.HasExited) { throw 'Ubuntu guest unavailable' }
        Dashboard 'ubuntu-storage'
        wsl.exe --terminate $name
        if ($LASTEXITCODE) { throw 'Cannot stop Ubuntu fixture' }
        Wait-Until { !(wsl.exe --list --running --quiet | Where-Object { $_.Trim() -eq $name }) } 'Ubuntu stop'
    } finally {
        if ($imported) { wsl.exe --unregister $name }
        wsl.exe --unregister $standby
    }
    $deadline = [DateTime]::UtcNow.AddSeconds(100)
    while (Get-Process vmmemWSL -ErrorAction Ignore) {
        if ([DateTime]::UtcNow -gt $deadline) { throw 'Ubuntu VM did not return to idle' }
        Start-Sleep 2
    }
    return
}
function End-Session($session) {
    Write-Host "Terminating $session"
    # The CLI and the VM can exit in either order. Retry only while the
    # named VM is present, and verify its exit even if the CLI returns zero.
    if ($session -notmatch '^[a-zA-Z0-9_-]+$') { throw 'Unexpected fixture session name' }
    $vm = "vmmem$session"
    foreach ($attempt in 1,2) {
        if (!(Get-Process $vm -ErrorAction Ignore)) { return }
        $terminate = Start-Process wslc.exe -ArgumentList "--session $session system session terminate" -PassThru
        # Session shutdown can outlive the service's process grace period.
        if (!$terminate.WaitForExit(120000)) {
            Write-Warning "Termination client timed out on attempt $attempt"
            if (!$terminate.HasExited) { $terminate.Kill($true) }
        } elseif ($terminate.ExitCode) {
            Write-Warning "Termination client exited with $($terminate.ExitCode); checking VM exit"
        }
        $deadline = [DateTime]::UtcNow.AddSeconds(45)
        while (Get-Process $vm -ErrorAction Ignore) {
            if ([DateTime]::UtcNow -ge $deadline) { break }
            Start-Sleep -Milliseconds 500
        }
    }
    if (Get-Process $vm -ErrorAction Ignore) { throw "Fixture VM still running: $vm" }
}
if ($Scenario -eq 'sessions') {
    # `session enter` opens existing storage; it cannot initialize an empty directory.
    $storage = "$env:LOCALAPPDATA\wslc\sessions"
    if (Test-Path $storage) { throw 'Expected no existing session storage' }
    wslc.exe import "$base\root.tar" planeprobe:latest
    if ($LASTEXITCODE) { throw 'Local import failed' }
    $sessions = @((wslc.exe system info --format json | ConvertFrom-Json).Server.Sessions)
    if ($sessions.Count -ne 1) { throw 'Expected a single test session' }
    $first = $sessions[0].Name
    if ($first -notmatch '^wslc-cli-[a-z0-9_-]+$') { throw 'Unexpected default session name' }
    Wait-Until { Get-Process "vmmem$first" -ErrorAction Ignore } 'seed VM detection'
    # Allow the initial image import to release its storage handles.
    Start-Sleep 5
    End-Session $first
    Wait-Until { !(Get-Process vmmem* -ErrorAction Ignore) } 'fixture storage release'
    Move-Item -LiteralPath "$storage\$first" -Destination "$base\second"
    wslc.exe import "$base\root.tar" planeprobe:latest
    if ($LASTEXITCODE) { throw 'Default session initialization failed' }
    $second = 'zz-plane-alt'
    $ids = @{}
    $verified = $false
    try {
        Write-Host 'Entering second session'
        # session enter needs an interactive console, not a workflow stdin pipe.
        $shell = Start-Process wslc.exe -ArgumentList "system session enter --name $second `"$base\second`"" -WindowStyle Hidden -PassThru
        Wait-Until {
            if ($shell.HasExited) { throw "Temporary session exited: $($shell.ExitCode)" }
            ((wslc.exe system info --format json | ConvertFrom-Json).Server.Sessions.Name -contains $second)
        } 'second session'
        Get-Process vmmem* | Select-Object -ExpandProperty ProcessName
        foreach ($entry in @(@($first,'plane-a'),@($second,'plane-b'))) {
            $id = wslc.exe --session $entry[0] run --name $entry[1] -d planeprobe:latest /bin/sh -c "echo $($entry[1])-ready; exec sleep 600"
            if ($LASTEXITCODE -or $id -notmatch '^[a-f0-9]{64}$') { throw 'Fixture start failed' }
            $ids[$entry[0]] = $id
        }
        Dashboard 'switch-sessions'
        # Keep the first session alive when the selected one disappears.
        wslc.exe --session $second container stop $ids[$second]
        if ($LASTEXITCODE) { throw 'Cannot stop secondary fixture' }
        Dashboard 'selected-exited'
        # Start termination on the next discovery rather than an earlier queued event.
        $poll = [DateTime]::UtcNow.ToFileTimeUtc()
        Wait-Until { (CliStarts 'wslc.exe' $poll) -gt 0 } 'active polling before shutdown'
        End-Session $second
        $ids.Remove($second)
        Wait-Until { !(Get-Process "vmmem$second" -ErrorAction Ignore) } 'secondary VM exit'
        Dashboard 'lost-session'
        # Win32_ProcessStartTrace is delivered in batches. Compare creation times,
        # not delivery times, to exclude the discovery that reported the loss.
        $paused = [DateTime]::UtcNow.ToFileTimeUtc()
        Start-Sleep 8
        $starts = CliStarts 'wslc.exe' $paused
        Write-Host "CLI launches after session loss: $starts"
        if ($starts) {
            foreach ($event in Get-Event -SourceIdentifier WslStarts) {
                $record = $event.SourceEventArgs.NewEvent
                if ($record.ParentProcessID -eq $AppId -and [long]$record.TIME_CREATED -ge $poll) {
                    $delta = ([long]$record.TIME_CREATED - $paused) / 10000
                    Write-Host "$($record.ProcessName) event relative to pause: $delta ms"
                }
            }
            throw 'Session polling did not pause'
        }
        if (Get-Process "vmmem$second" -ErrorAction Ignore) { throw 'Stopped session returned' }
        Dashboard 'recover-session'
        if ((CliStarts 'wsl.exe') -or (Get-Process vmmemWSL -ErrorAction Ignore)) { throw 'Distro query in container-only test' }
        $verified = $true
    } finally {
        $failed = @()
        foreach ($name in @($second,$first)) {
            try {
                if (!(Get-Process "vmmem$name" -ErrorAction Ignore)) { continue }
                if ($ids[$name]) { wslc.exe --session $name container stop $ids[$name] }
                End-Session $name
            } catch {
                Write-Warning "Cleanup failed for ${name}: $_"
                $failed += $name
            }
        }
        if ($verified -and $failed.Count) { throw "Session cleanup failed: $failed" }
    }
    Wait-Until { !(Get-Process vmmem* -ErrorAction Ignore) } 'session cleanup'
    return
}
if ($Scenario -eq 'containers') {
    # Create the runner's first session explicitly via a local image import.
    $session = $null
    $verified = $false
    try {
        wslc.exe import "$base\root.tar" planeprobe:latest
        if ($LASTEXITCODE) { throw 'Local container import failed' }
        $sessions = @((wslc.exe system info --format json | ConvertFrom-Json).Server.Sessions)
        if ($sessions.Count -ne 1) { throw 'Expected just the imported session' }
        $session = $sessions[0].Name
        Write-Host "Starting test container"
        $id = wslc.exe --session $session run --name planeprobe -d planeprobe:latest /bin/sh -c 'echo plane-ready; exec sleep 600'
        if ($LASTEXITCODE -or $id -notmatch '^[a-f0-9]{64}$') { throw 'Cannot start test container' }
        Write-Host "Checking CLI stats"
        $listing = wslc.exe --session $session container list --all --no-trunc --format json | ConvertFrom-Json
        $stats = wslc.exe --session $session container stats --no-trunc --format json | ConvertFrom-Json
        if ($listing.ID -ne $id -or $listing.State -ne 'running' -or $stats.ID -ne $id -or $stats.PIDs -ne 1) { throw 'Unexpected CLI telemetry' }
        Dashboard 'container-actions'
        $after = wslc.exe --session $session container list --all --no-trunc --format json | ConvertFrom-Json
        if ($after.ID -ne $id -or $after.State -ne 'running') { throw 'Container did not return to running' }
        Start-Sleep 2
        $closed = CliStarts 'wslc.exe'
        Start-Sleep 7
        if (!$closed -or (CliStarts 'wslc.exe') -ne $closed) { throw 'Expected polling only while panel is open' }
        if ((CliStarts 'wsl.exe') -ne 0 -or (Get-Process vmmemWSL -ErrorAction Ignore)) { throw 'Unrelated distro query' }
        $verified = $true
    } finally {
        if ($session) {
            Write-Host "WSLC starts by the app: $(CliStarts 'wslc.exe')"
            if ($id -match '^[a-f0-9]{64}$') {
                wslc.exe --session $session container stop $id
            }
            try { End-Session $session } catch {
                if ($verified) { throw }
                Write-Warning "Cleanup failed for ${session}: $_"
            }
        }
    }
    Wait-Until { !(Get-Process vmmem* -ErrorAction Ignore) } 'container VM termination'
    Start-Sleep 2
    $before = CliStarts 'wslc.exe'
    Dashboard 'rescan-stopped'
    Start-Sleep 7
    if ((CliStarts 'wslc.exe') -ne $before -or (Get-Process vmmem* -ErrorAction Ignore)) { throw 'Woke a stopped session' }
    Write-Host 'PASS: stopped session stays cold'
    return
}
function Verify-DryRun {
    Dashboard 'enable-dry-run'
    Trace-Guests 'dry-run enabled'
    # This is an isolated hosted runner. Target 28% available for a 30%
    # trigger, keeping at least 2 GiB free. Never attempt to exhaust memory.
    $chunks = [Collections.Generic.List[byte[]]]::new()
    try {
        $os = Get-CimInstance Win32_OperatingSystem
        $total = [long]$os.TotalVisibleMemorySize * 1KB
        $target = [long]($total * 0.28)
        if ($target -lt 2GB) { throw 'Runner too small for controlled pressure' }
        $deadline = [DateTime]::UtcNow.AddSeconds(40)
        while (([long]$os.FreePhysicalMemory * 1KB) -gt $target) {
            if ($chunks.Count -ge 80 -or [DateTime]::UtcNow -ge $deadline -or
                ([long]$os.FreeVirtualMemory * 1KB) -lt 2560MB) { throw 'Pressure safety budget reached' }
            $chunk = [byte[]]::new(128MB)
            for ($i=0; $i -lt $chunk.Length; $i+=4096) { $chunk[$i] = 1 }
            $chunks.Add($chunk)
            $os = Get-CimInstance Win32_OperatingSystem
        }
        $available = [long]$os.FreePhysicalMemory * 1KB
        if ($available -lt 2GB) { throw 'Available memory below safety floor' }
        Write-Host "Dry run: $([Math]::Round(100*$available/$total,1))% Windows RAM available"
        Trace-Guests 'before dry run decision'
        Dashboard 'dry-decision'
    } finally {
        $chunks.Clear()
        $chunk = $null
        [GC]::Collect()
    }
}
$created = @()
function Start-Guest($name) {
    # Mount synchronously as the first operation in this disposable guest.
    if ($name -eq 'PlaneNoExec') {
        wsl.exe -d $name --cd / --exec mount -t tmpfs -o noexec,size=4m tmpfs /tmp
        if ($LASTEXITCODE) { throw 'Could not mount noexec /tmp' }
    }
    $keeper = Start-Process wsl.exe -ArgumentList "-d $name --cd / --exec sleep 600" -PassThru
    wsl.exe -d $name --cd / --exec sh -ec 'uname -r; ! command -v python3 && ! command -v python && ! grep -q " /mnt/c " /proc/mounts'
    if ($LASTEXITCODE -or $keeper.HasExited) { throw 'Expected Python-free guest without Windows mounts' }
}
function Assert-Collectors($primary, $secondary) {
    Wait-Until {
        $procs = @(Get-CimInstance Win32_Process -Filter "Name='wsl.exe' AND ParentProcessId=$AppId" | Where-Object { $_.CommandLine -match '--exec .*wslplane-collector-v1.* --interval ' -and $_.CommandLine -notmatch '--exec sh ' })
        $main = @($procs | Where-Object { $_.CommandLine -like "*$primary*--governor*" })
        $other = @($procs | Where-Object { $_.CommandLine -like "*$secondary*--no-vm*" })
        $ok = $main.Count -eq 1 -and $other.Count -eq [int][bool]$secondary -and $procs.Count -eq (1 + $other.Count)
        $ok
    } "primary $primary, secondary $secondary"
    Write-Host "PASS: single VM collector on $primary; secondary: $secondary"
}
try {
    foreach ($name in 'PlaneFirst','PlaneNext','PlaneNoExec') {
        wsl.exe --import $name "$base\$name" "$base\root.tar" --version 2
        if ($LASTEXITCODE) { throw 'WSL2 import failed' }
        $created += $name
    }
    Start-Guest PlaneFirst
    Dashboard 'first'
    Assert-Collectors PlaneFirst
    if (CliStarts 'wslc.exe') { throw 'Session discovery issued a CLI while no session was running' }
    Start-Guest PlaneNext
    wsl.exe -d PlaneNext --cd / --exec dd if=/dev/zero of=/fixture bs=1M count=128
    if ($LASTEXITCODE) { throw 'Failed to create cache fixture' }
    Assert-Collectors PlaneFirst PlaneNext
    Dashboard 'two-roots'
    # Hosted runner services can independently invoke the default distro.
    # Keep it on the survivor so a runner probe cannot restart the stopped fixture.
    wsl.exe --set-default PlaneNext
    if ($LASTEXITCODE) { throw 'Cannot select the disposable runner default' }
    wsl.exe --terminate PlaneFirst
    if ($LASTEXITCODE) { throw 'Failed to stop first guest' }
    Assert-Collectors PlaneNext
    Dashboard 'handover'
    Trace-Guests 'before pressure'
    Verify-DryRun
    Trace-Guests 'after pressure'
    Start-Guest PlaneNoExec
    Trace-Guests 'after noexec start'
    wsl.exe -d PlaneNoExec --cd / --exec grep -q ' /tmp tmpfs .*noexec' /proc/mounts
    if ($LASTEXITCODE) { throw 'Test guest could not mount private noexec /tmp' }
    Start-Sleep 5
    Trace-Guests 'after five seconds'
    Dashboard 'noexec'
    $running = @(wsl.exe --list --running --quiet | ForEach-Object { $_.Trim() })
    if ($LASTEXITCODE -or $running -contains 'PlaneFirst' -or $running -notcontains 'PlaneNext' -or $running -notcontains 'PlaneNoExec') {
        throw 'Unexpected running guest set after handover'
    }
    wsl.exe -d PlaneNoExec --cd / --exec sh -ec 'test ! -e /tmp/wslplane-collector-v1 && test ! -e /tmp/wslplane-collector-v1-user'
    if ($LASTEXITCODE) { throw 'Unusable collector left behind after failed staging' }
    # Check the actual guest processes, not transient wsl.exe retry wrappers.
    wsl.exe -d PlaneNoExec --cd / --exec sh -ec 'for file in /proc/[0-9]*/exe; do case $(readlink "$file") in /tmp/wslplane-collector*) exit 1;; esac; done'
    if ($LASTEXITCODE) { throw 'Collector is running in the noexec guest' }
    wsl.exe --terminate PlaneNoExec
    if ($LASTEXITCODE) { throw 'Failed to end the noexec fixture' }
    Assert-Collectors PlaneNext
    Dashboard 'handover'
} finally {
    foreach ($name in $created) {
        wsl.exe --unregister $name
        if ($LASTEXITCODE) { Write-Warning "Runner cleanup failed for $name" }
    }
}

# Let WSL idle naturally; never use a VM-wide shutdown to drive the test.
$deadline = [DateTime]::UtcNow.AddSeconds(100)
while (Get-Process vmmemWSL -ErrorAction Ignore) {
    if ([DateTime]::UtcNow -gt $deadline) { throw 'Distro VM did not return to idle' }
    Start-Sleep 2
}
