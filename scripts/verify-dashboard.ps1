# Use the Windows accessibility tree to exercise the production WebView2 build.
param([long]$Handle, [switch]$Edit, [string]$Live)
$ErrorActionPreference = 'Stop'
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'Disposable runner required' }
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,System.Windows.Forms
$root = [Windows.Automation.AutomationElement]::FromHandle([IntPtr]$Handle)
$scope = [Windows.Automation.TreeScope]::Descendants
function Find-Control($name, $property = [Windows.Automation.AutomationElement]::NameProperty) {
    $match = [Windows.Automation.PropertyCondition]::new($property, $name)
    for ($i = 0; $i -lt 80; $i++) {
        $control = $root.FindFirst($scope, $match)
        if ($control -and $control.Current.IsEnabled) { return $control }
        Start-Sleep -Milliseconds 200
    }
    throw "Control unavailable: $name"
}
function Click($name) {
    $control = Find-Control $name
    Invoke-Control $control
}
function Invoke-Control($control) {
    Write-Host "Activating $($control.Current.Name) ($($control.Current.ControlType.ProgrammaticName))"
    $pattern = $null
    if ($control.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) {
        $pattern.Invoke()
    } elseif ($control.TryGetCurrentPattern([Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$pattern)) {
        if ($pattern.Current.ExpandCollapseState -eq [Windows.Automation.ExpandCollapseState]::Expanded) {
            $pattern.Collapse()
        } else { $pattern.Expand() }
    } else {
        $control.SetFocus()
        [Windows.Forms.SendKeys]::SendWait('{ENTER}')
    }
    Start-Sleep -Milliseconds 300
}
function Editor {
    $box = Find-Control 'wsl' ([Windows.Automation.AutomationElement]::AutomationIdProperty)
    return $box.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern)
}
if ($Live) {
    $root = Find-Control ([Windows.Automation.ControlType]::Document) ([Windows.Automation.AutomationElement]::ControlTypeProperty)
    & "$PSScriptRoot/verify-live-ui.ps1" -Check $Live
    exit 0
}
# The header defaults to idle even before the first native telemetry response.
$null = Find-Control "Distro VM is stopped $([char]0x2014) passive watch active"
# Scope controls to WebView2 so Close cannot select the title-bar button.
$root = Find-Control ([Windows.Automation.ControlType]::Document) ([Windows.Automation.AutomationElement]::ControlTypeProperty)
$null = Find-Control "v$env:PACKAGE_VERSION"
Write-Host "Native dashboard is idle at v$env:PACKAGE_VERSION"
if (!$Edit) { exit 0 }
$ini = "$env:USERPROFILE\.wslconfig"
$yaml = "$env:LOCALAPPDATA\wslc\settings.yaml"
if ((Test-Path $ini) -or (Test-Path $yaml)) { throw 'Expected absent configurations' }
Click 'Configuration'
Click 'Insert example'
Click 'Create file'
$null = Find-Control 'Saved'
if (!(Test-Path $ini) -or (Test-Path $yaml) -or !(Select-String -Path $ini -Pattern 'memory=8GB' -Quiet)) {
    throw 'Expected only the selected example to be saved'
}
Write-Host 'Offline creation passed'
Click 'Close'
$fixture = "# preserve`r`n[wsl2]`r`nswap=0`r`nmemory=2GB`r`n"
$encoding = [Text.UTF8Encoding]::new($true)
[IO.File]::WriteAllText($ini, $fixture, $encoding)
Click 'Configuration'
(Editor).SetValue($fixture.Replace('2GB','3GB').Replace("`r`n","`n"))
Click 'Save'
$null = Find-Control 'Saved'
$expected = $encoding.GetPreamble() + $encoding.GetBytes($fixture.Replace('2GB','3GB'))
if ([Convert]::ToBase64String([IO.File]::ReadAllBytes($ini)) -ne [Convert]::ToBase64String($expected)) {
    throw 'BOM, comments or CRLF changed'
}
(Editor).SetValue("[wsl2]`nmemory=4GB`n")
[IO.File]::WriteAllText($ini, '# external')
Click 'Save'
$null = Find-Control 'The file changed on disk. Copy any edits you want to keep, then reload.'
if ([IO.File]::ReadAllText($ini) -ne '# external') { throw 'External edit overwritten' }
Click 'Reload'
Click 'Cancel'
Click 'Close'
Click 'Keep editing'
if ((Editor).Current.Value -notmatch 'memory=4GB') { throw 'Draft lost' }
Click 'Close'
Click 'Discard and close'
Write-Host 'BOM/CRLF, conflict and discard checks passed'
