Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
Import-Module (Join-Path $PSScriptRoot 'ImportBenchmark.Protocol.psm1') -Scope Local
Import-Module (Join-Path $PSScriptRoot 'ImportBenchmark.Report.psm1') -Scope Local

function Read-ImportWorkstationProtocol {
  param([Parameter(Mandatory = $true)][string]$Path)
  $resolved = (Resolve-Path -LiteralPath $Path -ErrorAction Stop).Path
  $definition = [IO.File]::ReadAllText($resolved, (New-Object Text.UTF8Encoding($false, $true))) | ConvertFrom-Json
  if ($definition.schemaVersion -ne 1 -or $definition.protocolId -cne 'import-optimization-workstation-20261219-v1' -or
      $definition.baselineRevision -cne 'fc0316f841ad2e134a4ac1998efb7324a9a9fd2a') {
    throw 'Unsupported workstation protocol identity or baseline'
  }
  if ($definition.resourceProfile.name -cne 'workstation' -or $definition.resourceProfile.rootBytes -ne 6442450944 -or
      $definition.resourceProfile.residentTargetBytes -ne 6442450944 -or $definition.resourceProfile.minimumHostPhysicalBytes -ne 34359738368 -or
      $definition.gates.maxImportProcessPeakRssMiB -ne 6144 -or $definition.oracle.resourcePolicySchemaVersion -ne 1) {
    throw 'Workstation profile resource requirements do not match the versioned contract'
  }
  if (($definition.measurement.workerBudgets -join ',') -cne '8,16' -or
      ($definition.measurement.bridgeWorkerBudgets -join ',') -cne '1,2,4') { throw 'Unsupported workstation worker matrix' }
  foreach ($value in @($definition.measurement.minimumFormalRuns, $definition.measurement.minimumWarmupRuns,
      $definition.measurement.pressureRuns, $definition.gates.confirmationRuns)) {
    if ($value -isnot [ValueType] -or $value -is [bool] -or [double]::IsNaN([double]$value) -or
        [double]::IsInfinity([double]$value) -or $value -le 0 -or $value -ne [Math]::Floor([double]$value)) {
      throw 'Workstation protocol trial counts must be positive integers'
    }
  }
  if ($definition.measurement.minimumFormalRuns -lt 5 -or $definition.measurement.minimumWarmupRuns -lt 1 -or
      $definition.measurement.pressureRuns -ne 1 -or $definition.measurement.formalRequiresRelease -ne $true -or
      $definition.gates.confirmationRuns -lt 5) { throw 'Workstation measurement requirements cannot weaken standard' }
  foreach ($gate in @(
      @{ name = 'minimumHotspotReductionPercent'; value = 10 },
      @{ name = 'minimumWorkflowReductionPercent'; value = 3 },
      @{ name = 'maximumOtherWorkflowRegressionPercent'; value = 3 },
      @{ name = 'maximumP95RegressionPercent'; value = 5 })) {
    $value = $definition.gates.($gate.name)
    if ($value -isnot [ValueType] -or $value -is [bool] -or $value -ne $gate.value) { throw 'Unsupported workstation performance gate' }
  }
  if ($definition.oracle.payloadSchemaVersion -ne 2 -or $definition.oracle.oracleVersion -ne 2 -or
      $definition.oracle.reportSchemaVersion -ne 1 -or
      $definition.oracle.order -cne 'canonical-primary-id; graph-nodes-before-edges' -or
      ($definition.oracle.requiredFullTables -join ',') -cne 'catalog,graph,timeline' -or
      $definition.measurement.analysisMode -cne 'metadataOnly' -or $definition.measurement.platform -cne 'windows') {
    throw 'Workstation protocol does not match the supported oracle contract'
  }
  [pscustomobject]@{ path = $resolved; sha256 = (Get-FileHash -LiteralPath $resolved -Algorithm SHA256).Hash.ToLowerInvariant(); definition = $definition }
}

function Assert-ImportWorkstationConfiguration {
  param($Protocol, [string]$RunKind, [int]$Runs, [int]$WarmupRuns, [bool]$Release, [int[]]$Workers, [bool]$Bridge)
  Assert-ImportBenchmarkRunConfiguration $Protocol $RunKind $Runs $WarmupRuns $Release
  $allowed = if ($Bridge) { @($Protocol.definition.measurement.bridgeWorkerBudgets) } else { @($Protocol.definition.measurement.workerBudgets) }
  if ($Workers.Count -eq 0 -or @($Workers | Where-Object { $_ -notin $allowed }).Count) {
    throw 'Workers must belong to the explicit workstation extension (8/16) or bridge (1/2/4) matrix'
  }
}

function Assert-ImportWorkstationPayload {
  param($Payload, [int]$Workers)
  Assert-ImportBenchmarkPayload -Payload $Payload -Workers $Workers
  $policy = $Payload.resourcePolicy
  if ($policy.schemaVersion -ne 1 -or $policy.profile -cne 'workstation' -or
      $policy.rootBytes -ne 6442450944 -or $policy.residentTargetBytes -ne 6442450944 -or
      $policy.rootEffectiveBytes -isnot [ValueType] -or $policy.rootEffectiveBytes -le 0 -or
      $policy.rootEffectiveBytes -gt $policy.rootBytes -or $policy.rootGrantedBytes -isnot [ValueType] -or
      $policy.rootGrantedBytes -lt 0 -or $policy.rootGrantedBytes -gt $policy.rootBytes -or
      $policy.observationScope -cne 'after-import-and-oracle') {
    throw 'Child did not activate the workstation resource policy'
  }
  foreach ($value in @($Payload.mftReadersMaxPartitionOpened, $policy.rootBytes, $policy.residentTargetBytes,
      $policy.rootEffectiveBytes, $policy.rootGrantedBytes)) {
    if ($value -isnot [ValueType] -or $value -is [bool] -or [double]::IsNaN([double]$value) -or
        [double]::IsInfinity([double]$value) -or $value -lt 0 -or $value -ne [Math]::Floor([double]$value)) {
      throw 'Child resource telemetry must contain finite nonnegative integer observations'
    }
  }
  if ($Payload.mftReadersMaxPartitionOpened -lt 1) { throw 'At least one opened MFT reader must be observed' }
  if ($Payload.mftReadersMaxPartitionOpened -gt $Payload.workersResolved -or
      $Payload.actualWorkerScope -cne 'max-single-partition-opened-mft-readers') { throw 'Invalid actual MFT reader observation' }
  $observed = @($Payload.report.partitionAggregates | Where-Object { $_.PSObject.Properties['mftReadersActual'] } |
    ForEach-Object { $_.mftReadersActual } | Measure-Object -Maximum).Maximum
  if ($null -eq $observed -or $Payload.mftReadersMaxPartitionOpened -ne $observed) { throw 'Actual MFT readers do not match import observations' }
}

function Get-ImportWorkstationAssessment {
  param($Protocol, [string]$RunKind, [object[]]$Conditions, [object[]]$Results, [object[]]$Warmups,
    [int]$Runs, [int]$WarmupRuns, [bool]$Release)
  $assessment = Get-ImportBenchmarkRunAssessment -Protocol $Protocol -RunKind $RunKind -Conditions $Conditions `
    -Results $Results -Warmups $Warmups -Runs $Runs -WarmupRuns $WarmupRuns -Release $Release
  $violations = New-Object 'System.Collections.Generic.List[string]'
  foreach ($violation in $assessment.violations) { $violations.Add($violation) }
  foreach ($trial in @($Results) + @($Warmups)) {
    $condition = @($Conditions | Where-Object { $_.key -ceq $trial.condition })
    if ($condition.Count -ne 1) { continue }
    try { Assert-ImportWorkstationPayload -Payload $trial.payload -Workers $condition[0].workers }
    catch { $violations.Add("Invalid workstation payload: $($_.Exception.Message)") }
  }
  $assessment.violations = $violations.ToArray()
  $assessment.measurementGatesPassed = $violations.Count -eq 0
  $assessment.formalMeasurement = $RunKind -eq 'Formal' -and $violations.Count -eq 0
  $assessment | Add-Member -NotePropertyName resourceProfile -NotePropertyValue 'workstation'
  $assessment | Add-Member -NotePropertyName resultClass -NotePropertyValue 'new-profile-extension-not-same-resource-speedup'
  $assessment
}

Export-ModuleMember -Function Read-ImportWorkstationProtocol, Assert-ImportWorkstationConfiguration, Assert-ImportWorkstationPayload, Get-ImportWorkstationAssessment
