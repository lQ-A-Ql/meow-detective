#Requires -Version 7.0

function Get-PrivateSampleProcessTree {
    param(
        [Parameter(Mandatory)][int]$RootId,
        [Parameter(Mandatory)][DateTime]$StartedUtc
    )

    $processes = @(
        Get-CimInstance Win32_Process |
            Where-Object { $_.CreationDate.ToUniversalTime() -ge $StartedUtc }
    )
    $ids = [Collections.Generic.HashSet[int]]::new()
    $instances = @{}
    foreach ($process in $processes) { $instances[[int]$process.ProcessId] = $process }
    if (-not $instances.ContainsKey($RootId)) { return @() }
    [void]$ids.Add($RootId)
    do {
        $added = $false
        foreach ($process in $processes) {
            if ($ids.Contains([int]$process.ParentProcessId) -and
                $process.CreationDate -ge $instances[[int]$process.ParentProcessId].CreationDate -and
                $ids.Add([int]$process.ProcessId)) {
                $added = $true
            }
        }
    } while ($added)
    return @($ids | ForEach-Object { $instances[$_] })
}

function Invoke-PrivateSampleProcess {
    param(
        [Parameter(Mandatory)][Diagnostics.ProcessStartInfo]$StartInfo,
        [Parameter(Mandatory)][string]$LogRoot,
        [Parameter(Mandatory)][ValidateRange(1, 30)][int]$TimeoutMinutes,
        [string]$StagePattern = '\[(?:stage|storage-import|raid-import|k8s-import)|timing:|phase.*(?:finished|completed|failed)|content identity|collection.*completed'
    )

    New-Item -ItemType Directory -Force -Path $LogRoot | Out-Null
    $stdout = Join-Path $LogRoot 'stdout.log'
    $stderr = Join-Path $LogRoot 'stderr.log'
    $monitor = Join-Path $LogRoot 'monitor.jsonl'
    $stages = Join-Path $LogRoot 'stages.log'
    $resultPath = Join-Path $LogRoot 'result.json'
    $process = [Diagnostics.Process]::new()
    $process.StartInfo = $StartInfo
    $process.StartInfo.UseShellExecute = $false
    $process.StartInfo.CreateNoWindow = $true
    $process.StartInfo.RedirectStandardOutput = $true
    $process.StartInfo.RedirectStandardError = $true
    $outStream = [IO.File]::Open(
        $stdout, [IO.FileMode]::Create, [IO.FileAccess]::Write, [IO.FileShare]::ReadWrite)
    $errStream = [IO.File]::Open(
        $stderr, [IO.FileMode]::Create, [IO.FileAccess]::Write, [IO.FileShare]::ReadWrite)
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $startedAt = [DateTime]::UtcNow
    $cpuTotals = @{}
    $samples = [Collections.Generic.List[object]]::new()
    $timedOut = $false
    $processStarted = $false
    try {
        if (-not $process.Start()) { throw 'Private sample process did not start.' }
        $processStarted = $true
        $outTask = $process.StandardOutput.BaseStream.CopyToAsync($outStream)
        $errTask = $process.StandardError.BaseStream.CopyToAsync($errStream)
        while (-not $process.WaitForExit(5000)) {
            if ($clock.Elapsed.TotalMinutes -ge $TimeoutMinutes) {
                $timedOut = $true
                $process.Kill($true)
                break
            }
            $running = @(Get-PrivateSampleProcessTree -RootId $process.Id -StartedUtc $startedAt)
            $rssBytes = 0.0
            $threadCount = 0
            $handleCount = 0
            foreach ($child in $running) {
                $identity = '{0}:{1}' -f $child.ProcessId, $child.CreationDate.ToUniversalTime().Ticks
                $cpuTotals[$identity] = ([double]$child.KernelModeTime + [double]$child.UserModeTime) / 1e7
                $rssBytes += [double]$child.WorkingSetSize
                $threadCount += [int]$child.ThreadCount
                $handleCount += [int]$child.HandleCount
            }
            $cpuSeconds = 0.0
            foreach ($value in $cpuTotals.Values) { $cpuSeconds += $value }
            $disk = Get-CimInstance Win32_PerfFormattedData_PerfDisk_PhysicalDisk |
                Where-Object Name -eq '_Total' | Select-Object -First 1
            $cpu = Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor |
                Where-Object Name -eq '_Total' | Select-Object -First 1
            $sample = [pscustomobject]@{
                timestampUtc = [DateTime]::UtcNow.ToString('o')
                elapsedSeconds = $clock.Elapsed.TotalSeconds
                processCpuSeconds = $cpuSeconds
                rssMiB = $rssBytes / 1MB
                processes = $running.Count
                threads = $threadCount
                handles = $handleCount
                systemCpuPercent = [int]$cpu.PercentProcessorTime
                diskBusyPercent = [Math]::Clamp(100 - [int]$disk.PercentIdleTime, 0, 100)
                diskReadMiBPerSec = [double]$disk.DiskReadBytesPerSec / 1MB
                diskWriteMiBPerSec = [double]$disk.DiskWriteBytesPerSec / 1MB
            }
            $samples.Add($sample)
            $sample | ConvertTo-Json -Compress | Add-Content -LiteralPath $monitor -Encoding utf8
        }
        $process.WaitForExit()
        [void]$outTask.GetAwaiter().GetResult()
        [void]$errTask.GetAwaiter().GetResult()
        $outStream.Dispose()
        $errStream.Dispose()
        $stageLines = @(
            Select-String -LiteralPath $stdout, $stderr -Pattern $StagePattern |
                ForEach-Object Line
        )
        Set-Content -LiteralPath $stages -Value $stageLines -Encoding utf8
        $cpuCores = $null
        if ($samples.Count -ge 2) {
            $elapsed = $samples[-1].elapsedSeconds - $samples[0].elapsedSeconds
            if ($elapsed -gt 0) {
                $cpuCores = [Math]::Round(
                    ($samples[-1].processCpuSeconds - $samples[0].processCpuSeconds) / $elapsed, 2)
            }
        }
        $averages = [ordered]@{ cpuCores = $cpuCores }
        foreach ($metric in @('systemCpuPercent', 'diskBusyPercent', 'diskReadMiBPerSec', 'diskWriteMiBPerSec')) {
            $averages[$metric] = if ($samples.Count -eq 0) { $null } else {
                [Math]::Round(($samples | Measure-Object -Property $metric -Average).Average, 2)
            }
        }
        $result = [ordered]@{
            status = if ($timedOut) { 'timedOut' } elseif ($process.ExitCode -eq 0) { 'passed' } else { 'failed' }
            startedUtc = $startedAt.ToString('o')
            finishedUtc = [DateTime]::UtcNow.ToString('o')
            elapsedSeconds = [Math]::Round($clock.Elapsed.TotalSeconds, 3)
            timeoutMinutes = $TimeoutMinutes
            exitCode = $process.ExitCode
            logicalProcessors = [Environment]::ProcessorCount
            peakRssMiB = if ($samples.Count -eq 0) { $null } else {
                [Math]::Round(($samples | Measure-Object rssMiB -Maximum).Maximum, 2)
            }
            averages = $averages
            stdout = $stdout
            stderr = $stderr
            monitor = $monitor
            stages = $stages
        }
        $result | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $resultPath -Encoding utf8
        return [pscustomobject]$result
    } finally {
        if ($processStarted -and -not $process.HasExited) {
            $process.Kill($true)
            $process.WaitForExit()
        }
        $outStream.Dispose()
        $errStream.Dispose()
        $process.Dispose()
    }
}
