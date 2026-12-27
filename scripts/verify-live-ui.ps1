param($Check)
# Runs under Windows PowerShell with the document root from verify-dashboard.ps1.
function Match-Name($regex, [switch]$Interactive) {
    for ($i=0; $i -lt 50; $i++) {
        $items = $root.FindAll($scope, [Windows.Automation.Condition]::TrueCondition)
        foreach ($item in $items) {
            if ($item.Current.Name -match $regex -and (!$Interactive -or $item.Current.IsKeyboardFocusable)) { return $item }
        }
        Start-Sleep -Milliseconds 250
    }
    $items | ForEach-Object { $_.Current.Name } | Where-Object { $_ -match 'unavailable|failed|collector|No active|^WSL containers|^VHDX storage|^Host-pressure|^Session is|^Recent events' } | Select-Object -First 6 | Write-Host
    throw "Missing UI matching $regex"
}
function Open-Panel($name) {
    $button = Match-Name ([regex]::Escape($name)) -Interactive
    Invoke-Control $button
}
function Guest-Tabs {
    $condition = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty, [Windows.Automation.ControlType]::TabItem)
    foreach ($tab in $root.FindAll($scope, $condition)) {
        if ($tab.Current.Name -match '^(PlaneFirst|PlaneNext|PlaneNoExec)(?:\s*\d+)?(?:\s*RSS)?$') { $Matches[1] }
    }
}
function Assert-Tabs([string[]]$expected) {
    for ($i=0; $i -lt 60; $i++) {
        $actual = @(Guest-Tabs)
        if (!(Compare-Object $expected $actual)) { return }
        Start-Sleep -Milliseconds 250
    }
    throw "Expected tabs $expected; found $actual"
}
function Assert-Memory {
    $null = Find-Control 'Linux memory breakdown'
    $null = Match-Name '^Root collector active'
}
switch ($Check) {
    'enable-dry-run' {
        Open-Panel 'Host-pressure governor'
        $null = Find-Control 'Start dry run'
        foreach ($field in @(@('Available RAM (%)','30'),@('Minimum cache (MiB)','64'),@('Sustain for (s)','5'))) {
            $box = Match-Name ([regex]::Escape($field[0])) -Interactive
            $box.GetCurrentPattern([Windows.Automation.ValuePattern]::Pattern).SetValue($field[1])
        }
        Click 'Start dry run'
        $null = Match-Name 'Apply dry run'
    }
    'dry-decision' {
        $null = Match-Name 'Dry run .*would drop page cache'
        Click 'Turn off'
        $null = Find-Control 'Start dry run'
        Open-Panel 'Host-pressure governor'
    }
    'first' {
        Assert-Tabs @('PlaneFirst')
        Assert-Memory
        Open-Panel 'WSL containers'
        $null = Find-Control 'No active container sessions.'
        Open-Panel 'WSL containers'
    }
    'two-roots' {
        Assert-Tabs @('PlaneFirst','PlaneNext')
        Open-Panel 'VHDX storage'
        $null = Find-Control 'Refresh disks'
        $null = Match-Name '[KMG]iB / .*GiB'
        $measurements = @($root.FindAll($scope, [Windows.Automation.Condition]::TrueCondition) |
            ForEach-Object { $_.Current.Name } | Where-Object { $_ -match '^[0-9.]+ [KMG]iB / [0-9.]+ GiB$' } | Sort-Object -Unique)
        Write-Host "Root usage: $($measurements -join '; ')"
        if ($measurements.Count -ne 2) { throw 'Expected two distinct root measurements' }
        Open-Panel 'VHDX storage'
    }
    'handover' {
        Assert-Tabs @('PlaneNext')
        Assert-Memory
    }
    'noexec' {
        $null = Match-Name 'noexec mount option'
        Assert-Tabs @('PlaneNext')
        Assert-Memory
    }
    'container-actions' {
        Open-Panel 'WSL containers'
        $null = Match-Name '^planeprobe( planeprobe:latest)?$'
        $null = Find-Control 'running'
        $null = Match-Name '[KMG]iB / .*GiB'
        Click 'Logs'
        $null = Match-Name 'plane-ready'
        Click 'Close logs'
        foreach ($action in 'restart','stop','start') {
            $button = $action.Substring(0,1).ToUpper() + $action.Substring(1)
            Click $button
            Click 'Cancel'
            Click $button
            Click "Confirm $action"
            $null = Match-Name "$action completed"
            if ($action -eq 'stop') { $null = Find-Control 'exited' }
            else { $null = Find-Control 'running' }
        }
        $null = Match-Name 'Recent events.*\([1-9]'
        Open-Panel 'WSL containers'
    }
    'rescan-stopped' {
        Open-Panel 'WSL containers'
        Click 'Rescan sessions'
        $null = Find-Control 'No active container sessions.'
    }
    default { throw "Unrecognized live test $Check" }
}
