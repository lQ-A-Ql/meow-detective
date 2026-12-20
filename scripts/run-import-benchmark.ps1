<#
.SYNOPSIS
Repeatable NTFS import matrix with per-process measurements and correctness oracles.
.EXAMPLE
./scripts/run-import-benchmark.ps1 -Records 100000 -Runs 5 -WarmupRuns 1 -Release -RunKind Formal
.EXAMPLE
./scripts/run-import-benchmark.ps1 -FixturePath C:\evidence\disk.E01 -Runs 5 -Release
#>
[CmdletBinding()]
param(
  [string]$FixturePath = '',
  [ValidateRange(32, 1100000)][int]$Records = 100000,
  [ValidateSet('raw', 'e01')][string[]]$Formats = @('raw', 'e01'),
  [ValidateSet('resident', 'indexed-fragmented')][string]$Scenario = 'resident',
  [ValidateRange(1, 4)][int[]]$Workers = @(1, 2, 4),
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
foreach ($module in @('Process', 'Input', 'Report', 'Protocol')) {
  Import-Module (Join-Path $PSScriptRoot "lib/ImportBenchmark.$module.psm1") -Force
}
$repo = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
if (-not $env:OS -or $env:OS -ne 'Windows_NT') { throw 'This benchmark currently targets Windows' }
if ($Workers.Count -eq 0 -or $Formats.Count -eq 0) { throw 'Select at least one worker budget and format' }
if ($PSBoundParameters.ContainsKey('FixturePath') -and [string]::IsNullOrWhiteSpace($FixturePath)) {
  throw 'An explicit FixturePath must not be empty; a missing real input is not a synthetic trial'
}
if (-not $ProtocolPath) { $ProtocolPath = Join-Path $PSScriptRoot 'baselines/import-optimization-standard-protocol-v3.json' }
$protocol = Read-ImportBenchmarkProtocol -Path $ProtocolPath
Assert-ImportBenchmarkRunConfiguration $protocol $RunKind $Runs $WarmupRuns ([bool]$Release)
Import-Module (Join-Path $PSScriptRoot 'lib/ImportBenchmark.Matrix.psm1') -Force
Invoke-ImportBenchmarkMatrix -ScriptsRoot $PSScriptRoot -Protocol $protocol -FixturePath $FixturePath `
  -Records $Records -Formats $Formats -Scenario $Scenario -Workers $Workers -Runs $Runs `
  -WarmupRuns $WarmupRuns -Seed $Seed -OutputDir $OutputDir -RunKind $RunKind -Release ([bool]$Release) `
  -SyntheticOptionsExplicit ($PSBoundParameters.ContainsKey('Records') -or $PSBoundParameters.ContainsKey('Formats') -or $PSBoundParameters.ContainsKey('Scenario'))
