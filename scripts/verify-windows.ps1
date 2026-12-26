param([Parameter(Mandatory)][ValidateSet('portable','msi','nsis')]$Package)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'Disposable hosted Windows runner required'
}
$ini = "$env:USERPROFILE\.wslconfig"
$yaml = "$env:LOCALAPPDATA\wslc\settings.yaml"
if ((Test-Path $ini) -or (Test-Path $yaml) -or (Get-Process wslplane,vmmem,vmmemWSL -ErrorAction Ignore)) {
    throw 'Expected a clean profile and cold VM'
}
if (!$env:PACKAGE_SHA) { $env:PACKAGE_SHA = $env:GITHUB_SHA }
Write-Host "$Package @ $env:PACKAGE_SHA on $env:ImageOS $env:ImageVersion ($([Environment]::OSVersion.Version))"
$assets = (Resolve-Path release-assets).Path
$files = @{}
foreach ($line in Get-Content "$assets\SHA256SUMS.txt") {
    if ($line -notmatch '^([a-f0-9]{64})  ([\w. -]+\.(zip|exe|msi))$') { throw 'Bad checksum entry' }
    $file = Join-Path $assets $Matches[2]
    if ((Get-FileHash -LiteralPath $file).Hash -ne $Matches[1]) { throw "Hash mismatch: $file" }
    $files[$Matches[3]] = $file
}
if ($files.Count -ne 3) { throw 'Expected three verified packages' }
Write-Host 'All three SHA256 sums verified'
function Run-Installer($file, $arguments) {
    $p = Start-Process -FilePath $file -ArgumentList $arguments -PassThru -Wait
    if ($p.ExitCode -ne 0) { throw "$file failed: $($p.ExitCode)" }
}
function Wait-Until($test, $label) {
    for ($i = 0; $i -lt 150; $i++) {
        if (& $test) { return }
        Start-Sleep -Milliseconds 200
    }
    throw "Timed out: $label"
}
# Exercise tray-icon 0.25's actual callback and the native popup, not a test-only app command.
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public static class TrayProbe {
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern IntPtr FindWindowEx(IntPtr p, IntPtr after, string cls, string title);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] static extern bool PostMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr h, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] static extern int GetMenuItemCount(IntPtr menu);
    [DllImport("user32.dll")] static extern uint GetMenuItemID(IntPtr menu, int pos);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetMenuString(IntPtr menu, int pos, StringBuilder s, int len, uint flags);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetClassName(IntPtr h, StringBuilder s, int len);
    [DllImport("user32.dll", CharSet=CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int len);
    public static string Windows(uint pid) {
        IntPtr h = IntPtr.Zero;
        var output = new StringBuilder();
        while ((h = FindWindowEx(IntPtr.Zero,h,null,null)) != IntPtr.Zero) {
            uint owner; GetWindowThreadProcessId(h, out owner);
            if (pid != owner) continue;
            var cls = new StringBuilder(128);
            var title = new StringBuilder(128);
            GetClassName(h,cls,128);
            GetWindowText(h,title,128);
            output.Append($" {h}:{cls}/{title}");
        }
        return output.ToString();
    }
    public static IntPtr Find(uint pid, string cls) {
        IntPtr h = IntPtr.Zero;
        while ((h = FindWindowEx(IntPtr.Zero,h,cls,null)) != IntPtr.Zero) {
            uint owner; GetWindowThreadProcessId(h, out owner);
            if (pid == owner) return h;
        }
        return IntPtr.Zero;
    }
    public static void Click(IntPtr tray, bool right) {
        if (!PostMessage(tray,6002,IntPtr.Zero,(IntPtr)(right ? 0x205 : 0x202))) throw new Exception("Tray click failed");
    }
    public static bool Quit(uint pid, IntPtr tray) {
        var popup = Find(pid,"#32768");
        if (popup == IntPtr.Zero) return false;
        var menu = SendMessage(popup,0x1e1,IntPtr.Zero,IntPtr.Zero); // MN_GETHMENU
        for (int i=0; i<GetMenuItemCount(menu); i++) {
            var label = new StringBuilder(128);
            GetMenuString(menu,i,label,128,0x400);
            if (label.ToString().Replace("&","") != "Quit WSLPlane") continue;
            var id = GetMenuItemID(menu,i);
            PostMessage(tray,0x1f,IntPtr.Zero,IntPtr.Zero); // WM_CANCELMODE
            return PostMessage(tray,0x111,(IntPtr)id,IntPtr.Zero); // WM_COMMAND
        }
        return false;
    }
}
'@
$dir = Join-Path $env:RUNNER_TEMP 'WSLPlane-smoke'
if (Test-Path $dir) { throw 'Target already exists' }
$exe = "$dir\wslplane.exe"
switch ($Package) {
    portable {
        Expand-Archive -LiteralPath $files.zip -DestinationPath $dir
        $exe = (Get-ChildItem $dir -Filter wslplane.exe -Recurse -File).FullName
        if (!(Test-Path "$(Split-Path $exe)\docs\windows-verification.md")) { throw 'Missing docs' }
    }
    nsis { Run-Installer $files.exe "/S /D=$dir" }
    msi { Run-Installer msiexec.exe "/i `"$($files.msi)`" /qn /norestart INSTALLDIR=`"$dir`"" }
}
if (!(Test-Path $exe)) { throw 'Package did not install the binary' }
Write-Host "Installed $Package"
$null = Register-CimIndicationEvent -Query "SELECT * FROM Win32_ProcessStartTrace WHERE ProcessName='wsl.exe' OR ProcessName='wslc.exe'" -SourceIdentifier WslStarts
try {
    $env:WEBVIEW2_USER_DATA_FOLDER = "$env:RUNNER_TEMP\WSLPlane-WebView2"
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--disable-gpu --remote-debugging-port=9222'
    $app = Start-Process -FilePath $exe -PassThru
    Wait-Until { $app.Refresh(); $app.MainWindowHandle -ne 0 } 'main window'
    Write-Host "Window: $($app.MainWindowTitle)"
    Start-Sleep 4
    $app.Refresh()
    Write-Host "Alive: $(!$app.HasExited); exit code: $($app.ExitCode); tray HWND: $([TrayProbe]::Find($app.Id,'tray_icon_app'))"
    $wv = @(Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe' AND ParentProcessId=$($app.Id)")
    Write-Host "WebView2 child count: $($wv.Count); browser flag: $([bool]($wv.CommandLine -match 'remote-debugging-port=9222')); profile: $(Test-Path $env:WEBVIEW2_USER_DATA_FOLDER)"
    Write-Host "App: $([TrayProbe]::Windows($app.Id))"
    Write-Host "Shell: $([bool](Get-Process explorer -ErrorAction Ignore)); responsive: $($app.Responding)"
    foreach ($browser in $wv) {
        Write-Host "Browser: $([TrayProbe]::Windows($browser.ProcessId)); version: $((Get-Process -Id $browser.ProcessId).ProductVersion)"
        Write-Host "Switches: $([regex]::Matches($browser.CommandLine, '--[a-z0-9_-]+').Value -join ' ')"
    }
    Get-NetTCPConnection -State Listen -LocalPort 9222 -ErrorAction SilentlyContinue | ForEach-Object { Write-Host "Listener: $($_.LocalAddress)" }
    if ($app.HasExited) { throw 'WSLPlane exited before dashboard checks' }
    node scripts/verify-dashboard.mjs edit
    $editFailed = $LASTEXITCODE -ne 0
    if ($editFailed) { Write-Warning 'Dashboard/editor checks failed; continuing tray checks' }
    Start-Sleep 6
    $tray = [TrayProbe]::Find($app.Id,'tray_icon_app')
    Write-Host "Before close: $([TrayProbe]::Windows($app.Id))"
    if ($tray -eq [IntPtr]::Zero -or !$app.CloseMainWindow()) { throw 'Missing tray or main window' }
    Start-Sleep 2
    Write-Host "After close: $([TrayProbe]::Windows($app.Id))"
    Wait-Until { $app.Refresh(); $app.MainWindowHandle -eq 0 } 'close to tray'
    Start-Sleep 2
    if ($app.HasExited) { throw 'Tray daemon exited' }
    [TrayProbe]::Click($tray,$false)
    Wait-Until { $app.Refresh(); $app.MainWindowHandle -ne 0 } 'reopen from tray'
    if (!$editFailed) {
        node scripts/verify-dashboard.mjs reopen
        if ($LASTEXITCODE) { throw 'Dashboard did not recover' }
    }
    [TrayProbe]::Click($tray,$true)
    Wait-Until { [TrayProbe]::Quit($app.Id,$tray) } 'native Quit menu item'
    if (!$app.WaitForExit(15000) -or $app.ExitCode -ne 0) { throw 'Quit failed' }
    Start-Sleep 2
    if (Get-Event -SourceIdentifier WslStarts -ErrorAction Ignore | Where-Object { $_.SourceEventArgs.NewEvent.ParentProcessID -eq $app.Id }) {
        throw 'Cold app launched WSL CLI'
    }
    Write-Host 'Window launch, close, tray reopen, Quit and cold-VM checks passed'
} finally {
    Unregister-Event -SourceIdentifier WslStarts
}
if (!(Test-Path $ini)) { Set-Content $ini '# keep' -NoNewline }
$null = New-Item -ItemType Directory -Path (Split-Path $yaml) -Force
Set-Content $yaml '# keep' -NoNewline
$before = (Get-FileHash $ini,$yaml).Hash -join ':'
switch ($Package) {
    nsis { Run-Installer "$dir\uninstall.exe" '/S' }
    msi { Run-Installer msiexec.exe "/x `"$($files.msi)`" /qn /norestart" }
    portable { Remove-Item -LiteralPath $dir -Recurse -Force }
}
Wait-Until { !(Test-Path $exe) } 'remove application'
if ($before -ne ((Get-FileHash $ini,$yaml).Hash -join ':')) { throw 'User configuration changed' }
Write-Host 'Removed application; both user configurations preserved'
if ($editFailed) { throw 'Dashboard/editor checks failed' }
