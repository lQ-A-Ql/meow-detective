<# Independent workstation extension; never use this report as a standard pass.
   Each measured child explicitly activates the workstation policy before root use.
   -Bridge selects 1/2/4 for same-worker resource-profile comparisons. #>
[CmdletBinding()]
param(
  [string]$FixturePath = '',
  [ValidateRange(32, 1100000)][int]$Records = 100000,
  [ValidateSet('raw', 'e01')][string[]]$Formats = @('raw', 'e01'),
  [ValidateSet('resident', 'indexed-fragmented')][string]$Scenario = 'resident',
  [ValidateRange(1, 16)][int[]]$Workers = @(8, 16),
  [switch]$Bridge,
  [ValidateRange(1, 100)][int]$Runs = 5,
  [ValidateRange(0, 10)][int]$WarmupRuns = 1,
  [int]$Seed = 20261016,
  [string]$OutputDir = '',
  [ValidateSet('Exploratory', 'Formal', 'Pressure')][string]$RunKind = 'Exploratory',
  [string]$ProtocolPath = '',
  [switch]$Release
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
Import-Module (Join-Path $PSScriptRoot 'lib/ImportBenchmark.Workstation.psm1') -Force
if (-not $env:OS -or $env:OS -ne 'Windows_NT') { throw 'This benchmark currently targets Windows' }
if ($Workers.Count -eq 0 -or $Formats.Count -eq 0) { throw 'Select at least one worker budget and format' }
if ($PSBoundParameters.ContainsKey('FixturePath') -and [string]::IsNullOrWhiteSpace($FixturePath)) {
  throw 'An explicit FixturePath must not be empty; a missing real input is not a synthetic trial'
}
if ($Bridge -and -not $PSBoundParameters.ContainsKey('Workers')) { $Workers = @(1, 2, 4) }
if (-not $ProtocolPath) { $ProtocolPath = Join-Path $PSScriptRoot 'baselines/import-optimization-workstation-protocol-v2.json' }
$protocol = Read-ImportWorkstationProtocol -Path $ProtocolPath
Assert-ImportWorkstationConfiguration $protocol $RunKind $Runs $WarmupRuns ([bool]$Release) $Workers ([bool]$Bridge)
$visibleKiB = (Get-CimInstance Win32_OperatingSystem -ErrorAction Stop).TotalVisibleMemorySize
$minimum = $protocol.definition.resourceProfile.minimumHostPhysicalBytes
if ($null -eq $visibleKiB -or ([uint64]$visibleKiB * 1KB) -lt $minimum) {
  throw "Workstation requires at least $($minimum / 1GB) GiB of physical memory visible to Windows; no fallback profile is permitted"
}
Import-Module (Join-Path $PSScriptRoot 'lib/ImportBenchmark.Matrix.psm1') -Force
Invoke-ImportBenchmarkMatrix -ScriptsRoot $PSScriptRoot -Protocol $protocol -FixturePath $FixturePath `
  -Records $Records -Formats $Formats -Scenario $Scenario -Workers $Workers -Runs $Runs `
  -WarmupRuns $WarmupRuns -Seed $Seed -OutputDir $OutputDir -RunKind $RunKind -Release ([bool]$Release) -Workstation `
  -SyntheticOptionsExplicit ($PSBoundParameters.ContainsKey('Records') -or $PSBoundParameters.ContainsKey('Formats') -or $PSBoundParameters.ContainsKey('Scenario'))
