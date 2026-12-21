Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../..')).Path
Import-Module (Join-Path $root 'scripts/lib/ImportBenchmark.Protocol.psm1') -Force
Import-Module (Join-Path $root 'scripts/lib/ImportBenchmark.Workstation.psm1') -Force
$baselines = Join-Path $root 'scripts/baselines'
# The frozen record describes its original checkout, not the current storage readers.
$historical = Get-Content (Join-Path $baselines 'import-optimization-contracts.json') -Raw -Encoding UTF8 | ConvertFrom-Json
if ($historical.schemaVersion -ne 1 -or $historical.oracleVersion -ne 2) { throw 'Frozen record changed version' }
$standard = Read-ImportBenchmarkProtocol (Join-Path $baselines 'standard-import-benchmark-protocol.json')
$workstation = Read-ImportWorkstationProtocol (Join-Path $baselines 'workstation-import-benchmark-protocol.json')
$sidecar = Get-Content (Join-Path $baselines 'import-benchmark-semantic-checks.json') -Raw -Encoding UTF8 | ConvertFrom-Json
foreach ($protocol in @($standard, $workstation)) {
  if ($protocol.definition.oracle.oracleVersion -ne $sidecar.tableOracleVersion) { throw 'Table and semantic oracle contracts disagree' }
}
if ($sidecar.schemaVersion -ne 1 -or $sidecar.sidecarVersion -ne 4 -or $sidecar.tableOracleVersion -ne 3 -or
    ($sidecar.analysisModes -join ',') -cne 'metadataOnly,fullContent' -or $sidecar.byteOracles.Count -ne 5) { throw 'Semantic sidecar contract drifted' }
Write-Host 'Import benchmark fingerprint and semantic contracts agree; frozen record remains historical'
