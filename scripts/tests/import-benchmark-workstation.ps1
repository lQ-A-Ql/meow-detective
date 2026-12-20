Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../..')).Path
Import-Module (Join-Path $root 'scripts/lib/ImportBenchmark.Workstation.psm1') -Force
Import-Module (Join-Path $root 'scripts/lib/ImportBenchmark.Protocol.psm1') -Force
$protocolPath = Join-Path $root 'scripts/baselines/import-optimization-workstation-protocol-v3.json'
$protocol = Read-ImportWorkstationProtocol $protocolPath
$checks = 0
function Assert-True([bool]$Value, [string]$Message) {
  if (-not $Value) { throw $Message }; $script:checks++
}
function Assert-Throws([scriptblock]$Action, [string]$Message) {
  $threw = $false
  try { & $Action | Out-Null } catch { $threw = $true }
  Assert-True $threw "Expected rejection: $Message"
}
function New-Trial([int]$Round = 2) {
  [pscustomobject]@{ condition = 'raw-w8'; input = 0; warmup = $Round -eq 1; round = $Round; sequence = $Round
    payload = [pscustomobject]@{
      schemaVersion = 2; oracleVersion = 3; oracleOrder = 'canonical-primary-id; graph-nodes-before-edges'
      analysisMode = 'metadataOnly'; platform = 'windows'; workersRequested = 8; workersResolved = 8
      mftReadersMaxPartitionOpened = 4; actualWorkerScope = 'max-single-partition-opened-mft-readers'
      resourcePolicy = [pscustomobject]@{ schemaVersion = 1; profile = 'workstation'; rootBytes = 6442450944L; residentTargetBytes = 6442450944L; rootEffectiveBytes = 6442450944L; rootGrantedBytes = 4096L; observationScope = 'after-import-and-oracle' }
      semanticOracle = [pscustomobject]@{ version = 3 }
      catalogRows = 9; graphRows = 60; timelineRows = 27
      catalogSha256 = ('a' * 64); graphSha256 = ('b' * 64); timelineSha256 = ('c' * 64)
      report = [pscustomobject]@{ schemaVersion = 1; processPeakRssMb = 6144
        samples = @([pscustomobject]@{ phase = 'workflow'; state = 'completed'; inclusive = $true; elapsedNs = 1e9 })
        partitionAggregates = @([pscustomobject]@{ phase = 'mftRead'; state = 'completed'; scannedRecords = 9; mftReadersActual = 4 }) }
    }
  }
}
$conditions = @([pscustomobject]@{ key = 'raw-w8'; input = 0; workers = 8 })
function Assess($Results, $Warmups) {
  Get-ImportWorkstationAssessment -Protocol $protocol -RunKind Formal -Conditions $conditions `
    -Results $Results -Warmups $Warmups -Runs 5 -WarmupRuns 1 -Release $true
}
Assert-ImportWorkstationConfiguration $protocol 'Formal' 5 1 $true @(8, 16) $false
Assert-ImportWorkstationConfiguration $protocol 'Formal' 5 1 $true @(1, 2, 4) $true
$results = @(2..6 | ForEach-Object { New-Trial $_ })
$warmups = @(New-Trial 1)
Assert-True (Assess $results $warmups).measurementGatesPassed 'Complete extension matrix should pass'
Assert-True ((Assess $results $warmups).resultClass -eq 'new-profile-extension-not-same-resource-speedup') 'Extension cannot imply same-resource speedup'
foreach ($workers in @(@(1, 4), @(8, 12), @(0), @())) {
  Assert-Throws { Assert-ImportWorkstationConfiguration $protocol 'Formal' 5 1 $true $workers $false } 'Invalid extension workers'
}
Assert-Throws { Assert-ImportWorkstationConfiguration $protocol 'Formal' 5 1 $true @(8) $true } 'Extension is not bridge'
Assert-Throws { Assert-ImportWorkstationConfiguration $protocol 'Formal' 4 1 $true @(8) $false } 'Incomplete formal runs'
Assert-Throws { Assert-ImportWorkstationConfiguration $protocol 'Formal' 5 0 $true @(8) $false } 'No warmup'
Assert-Throws { Assert-ImportWorkstationConfiguration $protocol 'Formal' 5 1 $false @(8) $false } 'Debug formal'
foreach ($mutation in @(
    { param($p) $p.PSObject.Properties.Remove('resourcePolicy') },
    { param($p) $p.resourcePolicy.profile = 'standard' },
    { param($p) $p.resourcePolicy.rootBytes = 1610612736 },
    { param($p) $p.resourcePolicy.residentTargetBytes = 2147483648 },
    { param($p) $p.resourcePolicy.rootGrantedBytes = 6442450944L; $p.resourcePolicy.rootEffectiveBytes = 0L },
    { param($p) $p.resourcePolicy.observationScope = 'requested' },
    { param($p) $p.mftReadersMaxPartitionOpened = 8 },
    { param($p) $p.mftReadersMaxPartitionOpened = $true },
    { param($p) $p.actualWorkerScope = 'requested' },
    { param($p) $p.report.processPeakRssMb = 6145 },
    { param($p) $p.report.processPeakRssMb = 0 },
    { param($p) $p.timelineSha256 = ('d' * 64) })) {
  $changed = New-Trial 6; & $mutation $changed.payload
  Assert-True (-not (Assess @($results[0..3] + $changed) $warmups).measurementGatesPassed) 'Invalid actual policy/worker/RSS/oracle must fail'
}
foreach ($field in @('rootEffectiveBytes', 'rootGrantedBytes')) {
  foreach ($invalid in @([double]::NaN, [double]::PositiveInfinity, [double]::NegativeInfinity, $true, 1.5)) {
    $changed = New-Trial 6; $changed.payload.resourcePolicy.$field = $invalid
    Assert-True (-not (Assess @($results[0..3] + $changed) $warmups).measurementGatesPassed) 'Byte observations must be finite integers'
  }
}
$zeroGranted = New-Trial 6; $zeroGranted.payload.resourcePolicy.rootGrantedBytes = 0
Assert-True (Assess @($results[0..3] + $zeroGranted) $warmups).measurementGatesPassed 'Zero grants after import is a valid observation'
Assert-True (-not (Assess $results[0..3] $warmups).measurementGatesPassed) 'Missing trial must fail'
$directory = Join-Path $root ('target/workstation-protocol-test-' + [guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $directory
$temporary = Join-Path $directory 'protocol.json'
try {
  foreach ($mutation in @(
      { param($p) $p.protocolId = 'import-optimization-standard-v3' },
      { param($p) $p.protocolId = 'import-optimization-workstation-20261219-v1' },
      { param($p) $p.baselineRevision = ('0' * 40) },
      { param($p) $p.resourceProfile.name = 'standard' },
      { param($p) $p.resourceProfile.rootBytes = 8589934592L },
      { param($p) $p.resourceProfile.minimumHostPhysicalBytes = 0L },
      { param($p) $p.resourceProfile.minimumHostPhysicalBytes = 32GB },
      { param($p) $p.gates.maxImportProcessPeakRssMiB = 6145 },
      { param($p) $p.measurement.workerBudgets = @(1, 2, 4) },
      { param($p) $p.measurement.minimumFormalRuns = 1 },
      { param($p) $p.oracle.oracleVersion = 2 },
      { param($p) $p.PSObject.Properties.Remove('resourceProfile') })) {
    $copy = Get-Content -LiteralPath $protocolPath -Raw | ConvertFrom-Json
    & $mutation $copy
    [IO.File]::WriteAllText($temporary, ($copy | ConvertTo-Json -Depth 20), (New-Object Text.UTF8Encoding($false)))
    Assert-Throws { Read-ImportWorkstationProtocol $temporary } 'Invalid protocol'
  }
} finally { Remove-Item -LiteralPath $temporary -ErrorAction SilentlyContinue; Remove-Item -LiteralPath $directory }
Assert-Throws { Read-ImportBenchmarkProtocol $protocolPath } 'Frozen standard validator must reject workstation'
Assert-Throws { Read-ImportWorkstationProtocol (Join-Path $root 'scripts/baselines/import-optimization-standard-protocol-v3.json') } 'Workstation cannot load standard'
$runner = Join-Path $root 'scripts/run-import-workstation-benchmark.ps1'
Assert-Throws { & $runner -FixturePath '' } 'Empty explicit fixture'
Assert-Throws { & $runner -Workers 12 } 'Unsupported workstation worker point'
Assert-Throws { & $runner -Workers 4 } 'No implicit bridge'
Assert-Throws { & (Join-Path $root 'scripts/run-import-benchmark.ps1') -ProtocolPath $protocolPath } 'Standard entry cannot load workstation'
Write-Host "Workstation protocol tests passed: $checks assertions"
