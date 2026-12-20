param([switch]$SelfTest)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# Numeric schema and compatibility fields remain valid.
$versionLabel = '(?<![a-z0-9_])v[._-]?[0-9]+(?![a-z0-9])'
$benchmarkName = '(?:import[-_. ]?(?:benchmark|optimization|profile|comparison)|semantic[-_. ]?oracle)'
$versionedName = "(?:$benchmarkName)[a-z0-9_.-]*[-_.]v[._-]?[0-9]+(?![a-z0-9])"
$benchmarkContext = 'import (?:benchmark|optimization)|(?:semantic|table|correctness) oracle|canonical (?:identity |table )?fingerprint|\u5bfc\u5165\u57fa\u51c6|\u6307\u7eb9'

function Test-ImportBenchmarkVersionLabel {
  param([string]$Path, [string]$Line)
  if ($Path -match '^docs/archive/') { return $false }
  if ($Line -match $versionedName) { return $true }
  $isBenchmarkFile = $Path -match '(?:^|/)[^/]*import[-_.]?(?:benchmark|optimization|profile|comparison)[^/]*$'
  $isBenchmarkLine = $Line -match $benchmarkContext
  return ($isBenchmarkFile -or $isBenchmarkLine) -and
    ($Line -match $versionLabel -or $Line -match '(?:Benchmark|Fingerprint|Oracle|Protocol)V[0-9]+')
}

if ($SelfTest) {
  $cases = @(
    @{ Path = 'scripts/baselines/import-optimization-standard-protocol-v3.json'; Line = 'scripts/baselines/import-optimization-standard-protocol-v3.json'; Expected = $true },
    @{ Path = 'scripts/example.ps1'; Line = 'import-optimization-workstation-v3'; Expected = $true },
    @{ Path = 'crates/app-services/tests/support/import_benchmark_stream.rs'; Line = 'struct FingerprintV4;'; Expected = $true },
    @{ Path = 'docs/benchmark-baseline.md'; Line = ([regex]::Unescape('\u5bfc\u5165\u57fa\u51c6 V3')); Expected = $true },
    @{ Path = 'scripts/baselines/standard-import-benchmark-protocol.json'; Line = '"oracleVersion": 3'; Expected = $false },
    @{ Path = 'crates/app-services/tests/import_benchmark.rs'; Line = 'Uuid::new_v4()'; Expected = $false },
    @{ Path = 'crates/app-services/tests/native_linux_preview_performance.rs'; Line = 'native-linux-e01-fingerprint/v1'; Expected = $false },
    @{ Path = 'docs/case-lifecycle-dataflow-protocol.md'; Line = 'Protobuf v3'; Expected = $false },
    @{ Path = 'docs/archive/old-plan.md'; Line = 'import-optimization-standard-v3'; Expected = $false },
    @{ Path = 'scripts/baselines/import-benchmark-semantic-checks.json'; Line = '"normalization": "Canonical table identity map"'; Expected = $false }
  )
  foreach ($case in $cases) {
    if ((Test-ImportBenchmarkVersionLabel $case.Path $case.Line) -ne $case.Expected) {
      throw "Naming check self-test failed: $($case.Path): $($case.Line)"
    }
  }
  Write-Host "Import benchmark naming self-test passed ($($cases.Count) cases)."
  return
}

$root = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$gitRoot = $root.Replace('\', '/')
$files = @(git -c "safe.directory=$gitRoot" -c core.quotePath=false -C $root ls-files --cached --others --exclude-standard -- README.md docs scripts crates/app-services/tests .github/workflows)
if ($LASTEXITCODE -ne 0) { throw 'Could not list import benchmark naming check inputs' }

$violations = @(
  foreach ($path in $files | Sort-Object -Unique) {
    if ($path -match '^docs/archive/' -or $path -notmatch '\.(md|ps1|psm1|rs|json|toml|ya?ml)$') { continue }
    if ($path -eq 'scripts/check-import-benchmark-naming.ps1') { continue }
    $fullPath = Join-Path $root $path
    if (-not (Test-Path -LiteralPath $fullPath -PathType Leaf)) { continue }
    if (Test-ImportBenchmarkVersionLabel $path $path) { '{0}: versioned filename' -f $path }
    $lineNumber = 0
    foreach ($line in Get-Content -LiteralPath $fullPath -Encoding UTF8) {
      $lineNumber++
      if (Test-ImportBenchmarkVersionLabel $path $line) { '{0}:{1}: {2}' -f $path, $lineNumber, $line.Trim() }
    }
  }
)
if ($violations.Count -gt 0) {
  $violations | ForEach-Object { Write-Host $_ }
  throw "Found $($violations.Count) version label(s) in import benchmark names. Use functional names."
}
Write-Host 'Import benchmark naming check passed.'
