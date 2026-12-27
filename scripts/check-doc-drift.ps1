param(
  [switch]$RenderMermaid
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$repoRoot = Resolve-Path (Join-Path $PSScriptRoot '..')
Set-Location -LiteralPath $repoRoot

function Read-Text {
  param([Parameter(Mandatory = $true)][string]$Path)
  return Get-Content -LiteralPath (Join-Path $repoRoot $Path) -Raw -Encoding UTF8
}

function Assert-Contains {
  param(
    [Parameter(Mandatory = $true)][string]$Content,
    [Parameter(Mandatory = $true)][string]$Needle,
    [Parameter(Mandatory = $true)][string]$Message
  )

  if (-not $Content.Contains($Needle)) {
    throw $Message
  }
}

function Assert-Equals {
  param(
    [Parameter(Mandatory = $true)]$Actual,
    [Parameter(Mandatory = $true)]$Expected,
    [Parameter(Mandatory = $true)][string]$Message
  )

  if ($Actual -ne $Expected) {
    throw "$Message Actual=$Actual Expected=$Expected"
  }
}

function Assert-Matches {
  param(
    [Parameter(Mandatory = $true)][string]$Content,
    [Parameter(Mandatory = $true)][string]$Pattern,
    [Parameter(Mandatory = $true)][string]$Message
  )

  if ($Content -notmatch $Pattern) {
    throw $Message
  }
}

function Assert-NotMatches {
  param(
    [Parameter(Mandatory = $true)][string]$Content,
    [Parameter(Mandatory = $true)][string]$Pattern,
    [Parameter(Mandatory = $true)][string]$Message
  )

  if ($Content -match $Pattern) {
    throw $Message
  }
}

function Get-KnownLimitationDocRows {
  param([Parameter(Mandatory = $true)][string]$Content)

  $lines = $Content -split "\r?\n"
  $sectionStart = -1
  for ($i = 0; $i -lt $lines.Count; $i++) {
    if ($lines[$i] -match '^## 2\.') {
      $sectionStart = $i
      break
    }
  }

  if ($sectionStart -lt 0) {
    throw 'known-unsupported-formats.md section 2 heading not found'
  }

  $rows = New-Object System.Collections.Generic.List[string]
  $tableStarted = $false
  for ($i = $sectionStart + 1; $i -lt $lines.Count; $i++) {
    $line = $lines[$i]
    if ($line -match '^## 3\.') {
      break
    }
    if ($line -match '^## ' -and $line -notmatch '^## 2\.') {
      break
    }
    if (-not $tableStarted) {
      if ($line -match '^\|') {
        $tableStarted = $true
      }
      continue
    }
    if ($line -match '^\|---\|---\|---\|---\|$') {
      continue
    }
    if ($line -match '^\| .+ \| .+ \| .+ \| .+ \|$') {
      $rows.Add($line)
      continue
    }
    if (-not [string]::IsNullOrWhiteSpace($line)) {
      break
    }
  }

  if ($rows.Count -eq 0) {
    throw 'known-unsupported-formats.md section 2 table rows not found'
  }

  return $rows
}

function Assert-TableFact {
  param(
    [Parameter(Mandatory = $true)][string]$Content,
    [Parameter(Mandatory = $true)][string]$StableMarker,
    [Parameter(Mandatory = $true)]$ExpectedValue,
    [Parameter(Mandatory = $true)][string]$Message
  )

  $matchingRows = @(
    foreach ($line in $Content -split '\r?\n') {
      if ($line -cnotmatch '^\s*\|' -or $line -cmatch '^\s*\|\s*:?-+') {
        continue
      }
      $rowCells = @(
        $line.Trim().Trim('|').Split('|') |
          ForEach-Object { $_.Trim() }
      )
      if ($rowCells.Count -gt 0 -and $rowCells[0].Trim('`') -ceq $StableMarker) {
        [pscustomobject]@{ Line = $line; Cells = $rowCells }
      }
    }
  )
  if ($matchingRows.Count -ne 1) {
    throw "$Message Expected exactly one row containing '$StableMarker', found $($matchingRows.Count)"
  }

  $cells = $matchingRows[0].Cells
  $expectedText = [string]$ExpectedValue
  if ($cells -cnotcontains $expectedText) {
    throw "$Message Expected exact cell '$expectedText', row='$($matchingRows[0].Line.Trim())'"
  }
}

$readme = Read-Text 'README.md'
$trackedAgents = @(git ls-files -- AGENTS.md)
if ($LASTEXITCODE -ne 0) {
  throw 'Unable to inspect tracked documentation'
}
$agents = if ($trackedAgents.Count -gt 0) { Read-Text 'AGENTS.md' } else { $null }
$docIndex = Read-Text 'docs/documentation-index.md'
$knownUnsupportedDoc = Read-Text 'docs/known-unsupported-formats.md'
$validationDoc = Read-Text 'docs/validation-trust-framework.md'
$knownLimitationsFact = Read-Text 'testdata/governance/v2-known-limitations.json' | ConvertFrom-Json
$benchmarkBaseline = Read-Text 'testdata/governance/v2-benchmark-baseline.json' | ConvertFrom-Json

$workspaceManifest = Read-Text 'Cargo.toml'
$workspaceMembersMatch = [regex]::Match(
  $workspaceManifest,
  '(?ms)^\[workspace\]\s*.*?^\s*members\s*=\s*\[(?<members>.*?)^\s*\]'
)
if (-not $workspaceMembersMatch.Success) {
  throw 'Cargo.toml workspace.members could not be parsed'
}
$crateCount = ([regex]::Matches(
    $workspaceMembersMatch.Groups['members'].Value,
    '"crates/[^"\r\n]+"'
  ) | Measure-Object).Count
$commandCount = (
  Read-Text 'apps/desktop/src-tauri/src/command_handler.rs' |
    Select-String -Pattern '(?m)^\s+[a-z][a-z0-9_]*,\s*$' -AllMatches |
    ForEach-Object { $_.Matches } |
    Measure-Object
).Count
# Source-scoped detail repositories live in persistence-source after S4b.
# Count tracked paths so empty or ignored local directories cannot affect CI facts.
$repositoryFiles = @(git ls-files -- 'crates/persistence-sqlite/src/repositories/' 'crates/persistence-source/src/repositories/')
if ($LASTEXITCODE -ne 0) {
  throw 'Unable to inspect tracked SQLite repository paths'
}
$repositoryNames = @(
  foreach ($path in $repositoryFiles) {
    if ($path -cmatch '/repositories/([^/]+_repo)(?:\.rs$|/)') {
      $Matches[1]
    }
  }
)
$repoCount = @($repositoryNames | Sort-Object -Unique).Count
$migrationRoots = @(
  (Join-Path $repoRoot 'crates/persistence-sqlite/src/migrations/scripts'),
  (Join-Path $repoRoot 'crates/persistence-source/src/migrations/scripts')
)
$migrationScripts = @(
  foreach ($migrationRoot in $migrationRoots) {
    if (-not (Test-Path -LiteralPath $migrationRoot -PathType Container)) {
      throw "Migration script directory is missing: $migrationRoot"
    }
    Get-ChildItem -LiteralPath $migrationRoot -File -Filter '*.sql'
  }
)
$migrationCount = $migrationScripts.Count
$pageCount = (Get-ChildItem -LiteralPath (Join-Path $repoRoot 'frontend/src/app/pages') -Filter '*.tsx' | Where-Object { $_.Name -notlike '*.test.tsx' } | Measure-Object).Count
$frontendTestCount = (
  Get-ChildItem -LiteralPath (Join-Path $repoRoot 'frontend/tests') -Recurse -File |
    Where-Object { $_.Name -like '*.test.ts' -or $_.Name -like '*.test.tsx' } |
    Measure-Object
).Count
$serviceModuleCount = (Get-ChildItem -LiteralPath (Join-Path $repoRoot 'crates/app-services/src') -Filter '*.rs' | Where-Object { $_.Name -ne 'lib.rs' } | Measure-Object).Count
$eventTopicCount = ([regex]::Matches(
    (Read-Text 'proto/meow/events/v1/events.proto'),
    '(?m)^    meow\.events\.[a-z]+\.v1\.[A-Za-z]+ [a-z_]+ = [0-9]+;'
  ) | Measure-Object).Count
$knownLimitationRows = Get-KnownLimitationDocRows $knownUnsupportedDoc
$moduleBaselineRows = @(Import-Csv -LiteralPath (Join-Path $repoRoot 'scripts/baselines/rust-module-size-baseline.csv'))
$functionBaselineRows = @(Import-Csv -LiteralPath (Join-Path $repoRoot 'scripts/baselines/rust-function-size-baseline.csv'))
$appServicesModuleDebtCount = @(
  $moduleBaselineRows | Where-Object { $_.path -like 'crates/app-services/*' }
).Count
$appServicesFunctionDebtCount = @(
  $functionBaselineRows | Where-Object { $_.path -like 'crates/app-services/*' }
).Count

Assert-Contains $readme "$crateCount Rust crates" 'README crate count is stale'
Assert-Contains $readme "$pageCount frontend pages" 'README frontend page count is stale'
Assert-Contains $readme "$commandCount Tauri commands" 'README Tauri command count is stale'
Assert-Contains $readme "$serviceModuleCount source modules" 'README app-services module count is stale'
Assert-Contains $readme "migration scripts ($migrationCount)" 'README migration script count is stale'
Assert-Contains $readme "$frontendTestCount test files" 'README frontend test file count is stale'

if ($null -ne $agents) {
  Assert-Contains $agents "$crateCount crates" 'AGENTS crate count is stale'
  Assert-Contains $agents "$commandCount Tauri commands" 'AGENTS Tauri command count is stale'
  Assert-Contains $agents "$repoCount logical SQLite repositories" 'AGENTS repository count is stale'
  Assert-Contains $agents "$migrationCount migration scripts" 'AGENTS migration count is stale'
  Assert-Contains $agents "$pageCount frontend pages" 'AGENTS frontend page count is stale'
  Assert-Contains $agents "$frontendTestCount frontend test files" 'AGENTS frontend test count is stale'
  Assert-Contains $agents "$eventTopicCount event topics" 'AGENTS event topic count is stale'
  Assert-Contains $agents 'experimental/volume-android' 'AGENTS is missing the experimental volume-android boundary'
  Assert-NotMatches `
    -Content $agents `
    -Pattern '`mcp-client`' `
    -Message 'AGENTS still lists the removed mcp-client crate'
} else {
  Write-Host 'AGENTS.md is workstation-local (untracked); skipping AGENTS fact checks'
}

Assert-TableFact $docIndex 'Rust workspace crate' $crateCount 'documentation-index crate count is stale'
Assert-TableFact $docIndex 'Tauri commands' $commandCount 'documentation-index command count is stale'
Assert-TableFact $docIndex 'app-services source modules' $serviceModuleCount 'documentation-index app-services module count is stale'
Assert-TableFact $docIndex 'SQLite repositories' "$repoCount logical repositories" 'documentation-index repository count is stale'
Assert-TableFact $docIndex 'SQLite migration scripts' $migrationCount 'documentation-index migration count is stale'
Assert-TableFact $docIndex 'frontend test files' $frontendTestCount 'documentation-index frontend test summary is stale'
Assert-TableFact $docIndex 'frontend/src/app/pages/*.tsx' $pageCount 'documentation-index frontend page row is stale'
Assert-TableFact $docIndex 'frontend/tests/**/*.{test,spec}.{ts,tsx}' $frontendTestCount 'documentation-index frontend test row is stale'
Assert-TableFact $docIndex 'apps/desktop/src-tauri/src/command_handler.rs' $commandCount 'documentation-index command path row is stale'
Assert-Equals $appServicesModuleDebtCount 0 'app-services module baseline debt was reintroduced'
Assert-Equals $appServicesFunctionDebtCount 0 'app-services function baseline debt was reintroduced'

Assert-Equals $knownLimitationsFact.documentedLimitCount $knownLimitationsFact.items.Count 'known limitations documentedLimitCount drifted'
Assert-Equals $knownLimitationRows.Count $knownLimitationsFact.documentedLimitCount 'known unsupported formats table row count drifted'
Assert-Contains $docIndex 'testdata/governance/v2-known-limitations.json' 'documentation-index is missing known limitations fact source'
Assert-Contains $validationDoc 'testdata/governance/v2-known-limitations.json' 'validation-trust-framework is missing known limitations fact source'

foreach ($item in $knownLimitationsFact.items) {
  Assert-Contains $knownUnsupportedDoc $item.item "known-unsupported-formats.md is missing item: $($item.item)"
  Assert-Contains $knownUnsupportedDoc $item.summary "known-unsupported-formats.md is missing summary: $($item.summary)"
}

$btrfs = @($knownLimitationsFact.items | Where-Object { $_.item -eq 'Btrfs 全部设备profile、feature与组合' })
$md = @($knownLimitationsFact.items | Where-Object { $_.category -eq 'Linux MD' })
Assert-Equals $btrfs.Count 1 'Expected one Btrfs profile limitation'
Assert-Equals $md.Count 1 'Expected one Linux MD limitation'
Assert-Equals $btrfs[0].status 'partial' 'Unexpected Btrfs support status'
Assert-Equals $md[0].status 'partial' 'Unexpected Linux MD support status'
foreach ($profile in @('SINGLE', 'RAID0', 'RAID1', 'RAID10', 'RAID1C3/1C4', 'RAID5/6', '缺失设备、降级池及其它组合保持未准入')) {
  Assert-Contains $btrfs[0].summary $profile "Btrfs scope is missing $profile"
}
foreach ($composition in @('GPT→EXT4', 'LVM linear→EXT4', '直接XFS', '单设备Btrfs', '其它组合继续独立准入')) {
  Assert-Contains $md[0].summary $composition "Linux MD scope is missing $composition"
}

# ── Benchmark baseline structural validation ─────────────────────
Assert-Contains $benchmarkBaseline.hostProfile 'Windows' 'benchmark-baseline hostProfile is missing Windows'
if ([string]::IsNullOrWhiteSpace($benchmarkBaseline.baselineVersion)) {
  throw 'benchmark-baseline requires a version identifier'
}
if ([DateTimeOffset]$benchmarkBaseline.lastVerifiedAt -gt [DateTimeOffset]::UtcNow) {
  throw 'benchmark-baseline lastVerifiedAt is in the future'
}
$requiredCheckCount = $benchmarkBaseline.requiredChecks.Count
$scenarioCount = $benchmarkBaseline.scenarios.Count
Assert-Contains $readme "v2-benchmark-baseline.json" 'README is missing benchmark baseline fact source'
Assert-Contains $docIndex "v2-benchmark-baseline.json" 'documentation-index is missing benchmark baseline fact source'

# Verify required checks reference existing scenarios
$scenarioKeys = @{}
foreach ($s in $benchmarkBaseline.scenarios) {
  $key = "$($s.datasetLevel)/$($s.scenario)"
  $scenarioKeys[$key] = $s
}
foreach ($check in $benchmarkBaseline.requiredChecks) {
  $key = "$($check.datasetLevel)/$($check.scenario)"
  if (-not $scenarioKeys.ContainsKey($key)) {
    throw "benchmark-baseline requiredCheck references nonexistent scenario: $key"
  }
}

# Verify all six scenarios exist for each dataset level
$requiredLevels = @('small','medium','large')
$requiredScenarios = @('search_query','file_tree_expand','file_paginate','timeline_filter','artifact_list','report_export')
foreach ($level in $requiredLevels) {
  foreach ($scenario in $requiredScenarios) {
    $key = "$level/$scenario"
    if (-not $scenarioKeys.ContainsKey($key)) {
      throw "benchmark-baseline is missing scenario: $key"
    }
  }
}
foreach ($level in $requiredLevels) {
  foreach ($scenario in $requiredScenarios) {
    $key = "$level/$scenario"
    $check = $benchmarkBaseline.requiredChecks | Where-Object {
      "$($_.datasetLevel)/$($_.scenario)" -eq $key
    } | Select-Object -First 1
    if ($null -eq $check) {
      throw "benchmark-baseline is missing required check: $key"
    }
  }
}

foreach ($path in @(
    'docs/expected-json-contract.md',
    'docs/error-classification-manual.md',
    'docs/benchmark-baseline.md',
    'docs/parser-support-matrix.md',
    'docs/mcp-security-model.md',
    'docs/export-and-media-safety.md'
  )) {
  if (-not (Test-Path -LiteralPath (Join-Path $repoRoot $path))) {
    throw "Required engineering document is missing: $path"
  }
  Assert-Contains $readme $path "README is missing engineering doc entry: $path"
  Assert-Contains $docIndex $path "documentation-index is missing engineering doc entry: $path"
}

if ($RenderMermaid) {
  Write-Host 'Mermaid rendering skipped: architecture and design documents are workstation-local'
}

Write-Host "Documentation drift guard passed"
