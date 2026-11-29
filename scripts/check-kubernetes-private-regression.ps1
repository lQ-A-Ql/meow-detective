#Requires -Version 7.0

param(
    [ValidateSet("Parsers", "Import", "Retained", "Services", "Artifacts")]
    [string]$Mode = "Import",
    [string]$FixtureRoot = $env:FORENSICS_K8S_CLUSTER_ROOT,
    [string]$OutputRoot = "",
    [string]$ExistingCaseRoot = "",
    [switch]$RequireFixture,
    [ValidateSet("Debug", "Release")]
    [string]$Profile = "Release",
    [ValidateRange(1, 30)]
    [int]$TimeoutMinutes = 30
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

function Get-DescendantProcessIds {
    param([Parameter(Mandatory = $true)][int]$RootId)

    $processes = @(Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId)
    $ids = [System.Collections.Generic.HashSet[int]]::new()
    [void]$ids.Add($RootId)
    do {
        $added = $false
        foreach ($process in $processes) {
            if ($ids.Contains([int]$process.ParentProcessId) -and
                $ids.Add([int]$process.ProcessId)) {
                $added = $true
            }
        }
    } while ($added)
    return @($ids)
}

$projectRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
if ([string]::IsNullOrWhiteSpace($FixtureRoot) -or
    -not (Test-Path -LiteralPath $FixtureRoot -PathType Container)) {
    $message = "FORENSICS_K8S_CLUSTER_ROOT is not set to a readable Kubernetes sample directory."
    if ($RequireFixture) {
        throw $message
    }
    Write-Host "SKIP: $message"
    exit 0
}

$resolvedFixtureRoot = (Resolve-Path -LiteralPath $FixtureRoot).Path
$members = @(
    Get-ChildItem -LiteralPath $resolvedFixtureRoot -File |
        Where-Object { $_.Extension -eq ".E01" } |
        Sort-Object Name
)
if ($members.Count -ne 4) {
    throw "Kubernetes fixture must contain exactly four primary E01 members; found $($members.Count)."
}

$vcvars = "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat"
if (-not (Test-Path -LiteralPath $vcvars -PathType Leaf)) {
    throw "Visual Studio 2022 vcvars64.bat was not found: $vcvars"
}
$cargo = Get-Command cargo -CommandType Application -ErrorAction Stop | Select-Object -First 1
if ($Mode -in @("Retained", "Services", "Artifacts")) {
    $ExistingCaseRoot = (Resolve-Path -LiteralPath $ExistingCaseRoot).Path
    if (-not (Test-Path -LiteralPath (Join-Path $ExistingCaseRoot "app.db") -PathType Leaf)) {
        throw "Retained case must contain app.db."
    }
}

if ([string]::IsNullOrWhiteSpace($OutputRoot)) {
    $OutputRoot = Join-Path $projectRoot "target/test-workspaces"
}
$resolvedOutputRoot = [System.IO.Path]::GetFullPath($OutputRoot)
New-Item -ItemType Directory -Force -Path $resolvedOutputRoot | Out-Null
$runName = "k8s-$([Guid]::NewGuid().ToString("N").Substring(0, 8))"
$runRoot = Join-Path $resolvedOutputRoot $runName
$scratchRoot = Join-Path $runRoot "scratch"
$caseRoot = Join-Path $runRoot "case"
New-Item -ItemType Directory -Force -Path $scratchRoot, $caseRoot | Out-Null

$stdoutPath = Join-Path $runRoot "stdout.log"
$stderrPath = Join-Path $runRoot "stderr.log"
$monitorPath = Join-Path $runRoot "monitor.log"
$stagesPath = Join-Path $runRoot "stages.log"
$resultPath = Join-Path $runRoot "result.json"

$cargoArguments = if ($Mode -eq "Parsers") {
    @(
        "test",
        "-p",
        "source-reconstruction",
        "--lib",
        "real_kubernetes_sample_",
        "--",
        "--ignored",
        "--nocapture",
        "--test-threads=1"
    )
} elseif ($Mode -eq "Artifacts") {
    @("test", "-p", "app-services", "--test", "kubernetes_artifact_parallel_private",
        "--", "--ignored", "--nocapture", "--test-threads=1")
} elseif ($Mode -eq "Services") {
    @("test", "-p", "app-services", "--test", "kubernetes_service_facts_private",
        "--", "--ignored", "--nocapture", "--test-threads=1")
} elseif ($Mode -eq "Retained") {
    @("test", "-p", "app-services", "--test", "kubernetes_sample_regression",
        "retained_kubernetes_case_matches_external_facts_and_auto_artifacts",
        "--", "--ignored", "--exact", "--nocapture", "--test-threads=1")
} else {
    @(
        "test",
        "-p",
        "app-services",
        "--test",
        "kubernetes_sample_regression",
        "real_kubernetes_e01_import_matches_external_identity_and_auto_analysis",
        "--",
        "--ignored",
        "--exact",
        "--nocapture",
        "--test-threads=1"
    )
}
if ($Profile -eq "Release") {
    $cargoArguments = @($cargoArguments[0], "--release") + @($cargoArguments | Select-Object -Skip 1)
}
$quotedCargoArguments = $cargoArguments | ForEach-Object { '"' + $_ + '"' }
$workerProfile = if ($Profile -eq "Release") { "--release" } else { "" }
$targetRoot = if ([string]::IsNullOrWhiteSpace($env:CARGO_TARGET_DIR)) {
    Join-Path $projectRoot "target"
} else { [IO.Path]::GetFullPath($env:CARGO_TARGET_DIR, $projectRoot) }
$workerPath = Join-Path $targetRoot "$(if ($Profile -eq 'Release') { 'release' } else { 'debug' })/meow-bolt-worker.exe"
$command = 'call "{0}" >nul && cd /d "{1}" && ("{2}" build -p containers-bolt --bin meow-bolt-worker {6} && "{2}" {3}) > "{4}" 2> "{5}"' -f `
    $vcvars,
    $projectRoot,
    $cargo.Source,
    ($quotedCargoArguments -join " "),
    $stdoutPath,
    $stderrPath,
    $workerProfile
Set-Content -LiteralPath $stdoutPath, $stderrPath, $monitorPath, $stagesPath -Value @() -Encoding utf8

$startInfo = [System.Diagnostics.ProcessStartInfo]::new()
$startInfo.FileName = $env:ComSpec
$startInfo.WorkingDirectory = $projectRoot
$startInfo.UseShellExecute = $false
$startInfo.CreateNoWindow = $true
$startInfo.Arguments = "/d /c $command"

$savedEnvironment = @{
    TEMP = $env:TEMP
    TMP = $env:TMP
    FORENSICS_K8S_CLUSTER_ROOT = $env:FORENSICS_K8S_CLUSTER_ROOT
    FORENSICS_K8S_CASE_OUTPUT_ROOT = $env:FORENSICS_K8S_CASE_OUTPUT_ROOT
    FORENSICS_K8S_RETAINED_CASE_ROOT = $env:FORENSICS_K8S_RETAINED_CASE_ROOT
    FORENSICS_BOLT_READER_EXE = $env:FORENSICS_BOLT_READER_EXE
}
$process = [System.Diagnostics.Process]::new()
$process.StartInfo = $startInfo
$clock = [System.Diagnostics.Stopwatch]::StartNew()
$startedAt = [DateTime]::UtcNow
$processStarted = $false
$timedOut = $false
$monitorSamples = [System.Collections.Generic.List[object]]::new()
$cpuTotals = @{}
$logicalProcessors = [Environment]::ProcessorCount

try {
    $env:TEMP = $scratchRoot
    $env:TMP = $scratchRoot
    $env:FORENSICS_K8S_CLUSTER_ROOT = $resolvedFixtureRoot
    $env:FORENSICS_BOLT_READER_EXE = $workerPath
    if ($Mode -eq "Import") {
        $env:FORENSICS_K8S_CASE_OUTPUT_ROOT = $caseRoot
    } elseif ($Mode -in @("Retained", "Services", "Artifacts")) {
        $env:FORENSICS_K8S_RETAINED_CASE_ROOT = $ExistingCaseRoot
    }

    Write-Host "KUBERNETES_SAMPLE_START mode=$Mode run=$runRoot timeoutMinutes=$TimeoutMinutes"
    if (-not $process.Start()) {
        throw "Kubernetes regression process did not start."
    }
    $processStarted = $true
    $deadline = [DateTime]::UtcNow.AddMinutes($TimeoutMinutes)

    while (-not $process.WaitForExit(10000)) {
        $processIds = Get-DescendantProcessIds -RootId $process.Id
        $running = @(Get-Process -Id $processIds -ErrorAction SilentlyContinue)
        foreach ($child in $running) {
            $identity = '{0}:{1}' -f $child.Id, $child.StartTime.ToUniversalTime().Ticks
            $cpuTotals[$identity] = $child.CPU
        }
        $cpuSeconds = ($cpuTotals.Values | Measure-Object -Sum).Sum
        $rssBytes = ($running | Measure-Object WorkingSet64 -Sum).Sum
        $threads = ($running | ForEach-Object Threads | Measure-Object).Count
        $handles = ($running | Measure-Object HandleCount -Sum).Sum
        $disk = Get-CimInstance Win32_PerfFormattedData_PerfDisk_PhysicalDisk |
            Where-Object Name -eq "_Total" |
            Select-Object -First 1
        $systemCpu = Get-CimInstance Win32_PerfFormattedData_PerfOS_Processor |
            Where-Object Name -eq "_Total" |
            Select-Object -First 1
        $sample = [pscustomobject]@{
            timestampUtc = [DateTime]::UtcNow
            elapsedSeconds = $clock.Elapsed.TotalSeconds
            processCpuSeconds = [double]$cpuSeconds
            rssMiB = [double]$rssBytes / 1MB
            processes = $running.Count
            threads = $threads
            handles = [int]$handles
            systemCpuPercent = [int]$systemCpu.PercentProcessorTime
            diskBusyPercent = [Math]::Clamp(100 - [int]$disk.PercentIdleTime, 0, 100)
            diskReadBytesPerSec = [double]$disk.DiskReadBytesPerSec
            diskWriteBytesPerSec = [double]$disk.DiskWriteBytesPerSec
        }
        $monitorSamples.Add($sample)
        $monitor = "{0} elapsed_s={1:N1} process_cpu_s={2:N1} rss_mib={3:N1} processes={4} threads={5} handles={6} system_cpu_pct={7} disk_busy_pct={8} disk_read_mib_s={9:N2} disk_write_mib_s={10:N2}" -f `
            $sample.timestampUtc.ToString("o"),
            $sample.elapsedSeconds,
            $sample.processCpuSeconds,
            $sample.rssMiB,
            $sample.processes,
            $sample.threads,
            $sample.handles,
            $sample.systemCpuPercent,
            $sample.diskBusyPercent,
            ($sample.diskReadBytesPerSec / 1MB),
            ($sample.diskWriteBytesPerSec / 1MB)
        Add-Content -LiteralPath $monitorPath -Value $monitor -Encoding utf8
        if ([DateTime]::UtcNow -ge $deadline) {
            $timedOut = $true
            Add-Content -LiteralPath $monitorPath `
                -Value "DEADLINE exceeded after $TimeoutMinutes minutes; terminating process tree." `
                -Encoding utf8
            $process.Kill($true)
            break
        }
    }

    $process.WaitForExit()
    $stageLines = @(
        Get-Content -LiteralPath $stderrPath -ErrorAction SilentlyContinue |
            Where-Object { $_ -match "\[(k8s-import|stage)" }
    )
    Set-Content -LiteralPath $stagesPath -Value $stageLines -Encoding utf8
    $averageCpuCores = $null
    if ($monitorSamples.Count -ge 2) {
        $first = $monitorSamples[0]
        $last = $monitorSamples[$monitorSamples.Count - 1]
        $elapsed = $last.elapsedSeconds - $first.elapsedSeconds
        if ($elapsed -gt 0) {
            $averageCpuCores = ($last.processCpuSeconds - $first.processCpuSeconds) / $elapsed
        }
    }
    $averages = [ordered]@{
        cpuCores = if ($null -eq $averageCpuCores) {
            $null
        } else {
            [Math]::Round($averageCpuCores, 2)
        }
        cpuPercentOfMachine = if ($null -eq $averageCpuCores) {
            $null
        } else {
            [Math]::Round(100 * $averageCpuCores / $logicalProcessors, 2)
        }
        systemCpuPercent = if ($monitorSamples.Count -eq 0) {
            $null
        } else {
            [Math]::Round(($monitorSamples | Measure-Object systemCpuPercent -Average).Average, 2)
        }
        diskBusyPercent = if ($monitorSamples.Count -eq 0) {
            $null
        } else {
            [Math]::Round(($monitorSamples | Measure-Object diskBusyPercent -Average).Average, 2)
        }
        diskReadMiBPerSec = if ($monitorSamples.Count -eq 0) {
            $null
        } else {
            [Math]::Round((($monitorSamples | Measure-Object diskReadBytesPerSec -Average).Average / 1MB), 2)
        }
        diskWriteMiBPerSec = if ($monitorSamples.Count -eq 0) {
            $null
        } else {
            [Math]::Round((($monitorSamples | Measure-Object diskWriteBytesPerSec -Average).Average / 1MB), 2)
        }
    }

    $status = if ($timedOut) {
        "timedOut"
    } elseif ($process.ExitCode -eq 0) {
        "passed"
    } else {
        "failed"
    }
    $result = [ordered]@{
        mode = $Mode
        profile = $Profile
        status = $status
        startedUtc = $startedAt.ToString("o")
        finishedUtc = [DateTime]::UtcNow.ToString("o")
        elapsedSeconds = [Math]::Round($clock.Elapsed.TotalSeconds, 3)
        timeoutMinutes = $TimeoutMinutes
        exitCode = $process.ExitCode
        fixtureRoot = $resolvedFixtureRoot
        logicalProcessors = $logicalProcessors
        caseRoot = if ($Mode -eq "Import") { Join-Path $caseRoot "k8s" } elseif ($Mode -in @("Retained", "Services", "Artifacts")) { $ExistingCaseRoot } else { $null }
        averages = $averages
        stdout = $stdoutPath
        stderr = $stderrPath
        monitor = $monitorPath
        stages = $stagesPath
    }
    $result | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $resultPath -Encoding utf8
    $result | ConvertTo-Json -Depth 5

    if ($timedOut) {
        exit 124
    }
    if ($process.ExitCode -ne 0) {
        exit $process.ExitCode
    }
} finally {
    if ($processStarted -and $process.HasExited -eq $false) {
        $process.Kill($true)
        $process.WaitForExit()
    }
    $process.Dispose()
    foreach ($name in $savedEnvironment.Keys) {
        [Environment]::SetEnvironmentVariable($name, $savedEnvironment[$name], "Process")
    }
}
