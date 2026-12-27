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
function Assert-Memory {
    $null = Find-Control 'Linux memory breakdown'
    $null = Match-Name '^Root collector active'
}
switch ($Check) {
    'first' {
        $null = Find-Control 'PlaneFirst'
        Assert-Memory
        Open-Panel 'WSL containers'
        $null = Find-Control 'No active container sessions.'
        Open-Panel 'WSL containers'
    }
    'two-roots' {
        $null = Find-Control 'PlaneFirst'
        $null = Find-Control 'PlaneNext'
        Open-Panel 'VHDX storage'
        $null = Find-Control 'Refresh disks'
        $null = Match-Name '[KMG]iB / .*GiB'
        Open-Panel 'VHDX storage'
    }
    'handover' {
        $null = Find-Control 'PlaneNext'
        Assert-Memory
        $old = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty, 'PlaneFirst')
        if ($root.FindFirst($scope,$old)) { throw 'Stale distro remained visible' }
    }
    'noexec' {
        $null = Match-Name 'noexec mount option'
        Assert-Memory
    }
    'container-actions' {
        Open-Panel 'WSL containers'
        $null = Find-Control 'planeprobe'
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
    }
    'rescan-stopped' {
        Click 'Rescan sessions'
        $null = Find-Control 'No active container sessions.'
    }
    default { throw "Unrecognized live test $Check" }
}
