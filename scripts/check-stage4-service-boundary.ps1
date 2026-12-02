param(
  [switch]$SelfTest
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'lib/RustGuard.Common.ps1')

$strictUtf8 = New-Object System.Text.UTF8Encoding($false, $true)
$errors = New-Object System.Collections.Generic.List[string]

function Read-StrictUtf8([string]$Path) {
  $bytes = [System.IO.File]::ReadAllBytes($Path)
  if ($bytes.Length -ge 3 -and
      $bytes[0] -eq 0xEF -and
      $bytes[1] -eq 0xBB -and
      $bytes[2] -eq 0xBF) {
    throw "UTF-8 BOM is not allowed: $Path"
  }
  return $strictUtf8.GetString($bytes)
}

function Get-LineCount([string]$Content) {
  if ($Content.Length -eq 0) {
    return 0
  }
  $count = [regex]::Matches($Content, "\r\n|\n|\r").Count
  if (-not $Content.EndsWith("`n") -and -not $Content.EndsWith("`r")) {
    $count++
  }
  return $count
}

function Get-MaskedRust([string]$Content) {
  return [Stage0.RustGuardLexicalMasker]::Mask($Content)
}

function Test-ModuleDeclaration(
  [string]$MaskedContent,
  [string]$ModuleName
) {
  $escaped = [regex]::Escape($ModuleName)
  return [regex]::IsMatch(
    $MaskedContent,
    "(?m)^\s*(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+$escaped\s*;"
  )
}

function Test-ForbiddenTauriDependency([string]$Name) {
  return $Name -match '^tauri(?:$|-)|^tauri-runtime(?:$|-)|^tauri-plugin-'
}

function Test-ModuleToken(
  [string]$MaskedContent,
  [string]$ModuleName
) {
  return [regex]::IsMatch(
    $MaskedContent,
    "\b$([regex]::Escape($ModuleName))\b"
  )
}

function Assert-NoModuleReferencesUnder(
  [string]$RelativeRoot,
  [string[]]$ForbiddenModules,
  [string]$BoundaryMessage
) {
  $absoluteRoot = Join-Path $repoRoot $RelativeRoot
  if (-not (Test-Path -LiteralPath $absoluteRoot -PathType Container)) {
    $errors.Add("missing Stage 4 module boundary root: $RelativeRoot")
    return
  }

  foreach ($file in Get-ChildItem -LiteralPath $absoluteRoot -Recurse -File -Filter '*.rs') {
    $masked = Get-MaskedRust (Read-StrictUtf8 $file.FullName)
    foreach ($moduleName in $ForbiddenModules) {
      if (Test-ModuleToken $masked $moduleName) {
        $relative = Get-RustGuardRelativePath -RepoRoot $repoRoot -Path $file.FullName
        $errors.Add("${BoundaryMessage}: $relative references $moduleName")
      }
    }
  }
}

function Assert-MaskedPattern(
  [string]$RelativePath,
  [string]$Pattern,
  [string]$Message
) {
  $absolutePath = Join-Path $repoRoot $RelativePath
  if (-not (Test-Path -LiteralPath $absolutePath -PathType Leaf)) {
    $errors.Add("missing Stage 4 invariant source: $RelativePath")
    return
  }
  $masked = Get-MaskedRust (Read-StrictUtf8 $absolutePath)
  if (-not [regex]::IsMatch(
      $masked,
      $Pattern,
      [System.Text.RegularExpressions.RegexOptions]::Singleline
    )) {
    $errors.Add($Message)
  }
}

function Invoke-SelfTest {
  if ((Get-LineCount "alpha`n") -ne 1 -or
      (Get-LineCount "alpha`nbeta") -ne 2 -or
      (Get-LineCount '') -ne 0) {
    throw 'Stage 4 self-test failed: line counting includes a trailing empty line'
  }

  $maskedFake = Get-MaskedRust @'
// GlobalFileId::parse(value)
let marker = "GlobalFileId::parse(value)";
'@
  if ($maskedFake -match 'GlobalFileId') {
    throw 'Stage 4 self-test failed: comments or strings can satisfy token checks'
  }

  $maskedReal = Get-MaskedRust 'let id = GlobalFileId::parse(value);'
  if ($maskedReal -notmatch 'GlobalFileId') {
    throw 'Stage 4 self-test failed: executable Rust tokens were masked'
  }

  if (-not (Test-ModuleDeclaration 'pub(crate) mod raw_bundle;' 'raw_bundle') -or
      (Test-ModuleDeclaration '// mod raw_bundle;' 'raw_bundle')) {
    throw 'Stage 4 self-test failed: module wiring detection is incorrect'
  }

  if (-not (Test-ForbiddenTauriDependency 'tauri-plugin-dialog') -or
      -not (Test-ForbiddenTauriDependency 'tauri-runtime') -or
      (Test-ForbiddenTauriDependency 'transport')) {
    throw 'Stage 4 self-test failed: Tauri dependency classification is incorrect'
  }

  $groupedImport = Get-MaskedRust 'use crate::{analysis_service, source_db};'
  if (-not (Test-ModuleToken $groupedImport 'analysis_service')) {
    throw 'Stage 4 self-test failed: grouped module imports are not detected'
  }
  $maskedModuleText = Get-MaskedRust @'
// file_service
let text = "derived_source_service";
'@
  if ((Test-ModuleToken $maskedModuleText 'file_service') -or
      (Test-ModuleToken $maskedModuleText 'derived_source_service')) {
    throw 'Stage 4 self-test failed: comments or strings trigger module boundaries'
  }

  Write-Host 'Stage 4 service boundary self-test passed'
}

if ($SelfTest) {
  Invoke-SelfTest
  exit 0
}

$facades = @(
  'crates/app-services/src/timeline_service.rs',
  'crates/app-services/src/staging.rs',
  'crates/app-services/src/parallel_enum.rs',
  'crates/app-services/src/import_pipeline.rs',
  'crates/evidence-access/src/file_service/mod.rs',
  'crates/app-services/src/artifact_service.rs',
  'crates/app-services/src/graph_service.rs',
  'crates/app-services/src/correlation/mod.rs',
  'crates/app-services/src/entity_resolution/mod.rs',
  'crates/app-services/src/rule_pack/mod.rs',
  'crates/analysis-core/src/analysis_service/extraction/browser.rs',
  'crates/analysis-core/src/analysis_service/extraction/registry/mod.rs',
  'crates/analysis-core/src/analysis_service/extraction/summary/linux.rs',
  'crates/analysis-core/src/analysis_service/extraction/summary/registry.rs',
  'crates/evidence-access/src/datasource_service/lvm.rs',
  'crates/app-services/src/governance/scoring.rs',
  'crates/import-core/src/import_analysis/mod.rs',
  'crates/app-services/src/notebook_service/mod.rs',
  'crates/app-services/src/report/mod.rs'
)

foreach ($relativePath in $facades) {
  $absolutePath = Join-Path $repoRoot $relativePath
  if (-not (Test-Path -LiteralPath $absolutePath -PathType Leaf)) {
    $errors.Add("missing Stage 4 service facade: $relativePath")
    continue
  }
  $lineCount = Get-LineCount (Read-StrictUtf8 $absolutePath)
  if ($lineCount -gt 200) {
    $errors.Add("Stage 4 service facade exceeds 200 lines: $relativePath ($lineCount)")
  }
}

$moduleManifest = @(
  @('crates/structure-runtime/src/lib.rs', 'structure_runtime', 'crates/structure-runtime/src/structure_runtime/mod.rs'),
  @('crates/structure-runtime/src/lib.rs', 'evidence_lineage', 'crates/structure-runtime/src/evidence_lineage.rs'),
  @('crates/structure-runtime/src/lib.rs', 'structure_import_service', 'crates/structure-runtime/src/structure_import_service.rs'),
  @('crates/structure-runtime/src/lib.rs', 'structure_run_service', 'crates/structure-runtime/src/structure_run_service.rs'),
  @('crates/structure-runtime/src/lib.rs', 'structure_run_control_service', 'crates/structure-runtime/src/structure_run_control_service.rs'),
  @('crates/structure-runtime/src/lib.rs', 'structure_run_query_service', 'crates/structure-runtime/src/structure_run_query_service.rs'),
  @('crates/structure-runtime/src/lib.rs', 'structure_run_event_service', 'crates/structure-runtime/src/structure_run_event_service.rs'),
  @('crates/structure-runtime/src/lib.rs', 'evidence_lineage_service', 'crates/structure-runtime/src/evidence_lineage_service.rs'),
  @('crates/app-services/src/timeline_service.rs', 'pagination', 'crates/app-services/src/timeline_service/pagination.rs'),
  @('crates/import-core/src/staging/mod.rs', 'merge', 'crates/import-core/src/staging/merge.rs'),
  @('crates/import-core/src/staging/mod.rs', 'partition_root', 'crates/import-core/src/staging/partition_root.rs'),
  @('crates/import-core/src/parallel_enum/mod.rs', 'coordinator', 'crates/import-core/src/parallel_enum/coordinator.rs'),
  @('crates/import-core/src/parallel_enum/mod.rs', 'batch_sink', 'crates/import-core/src/parallel_enum/batch_sink.rs'),
  @('crates/import-core/src/parallel_enum/ntfs/mod.rs', 'mft_scan', 'crates/import-core/src/parallel_enum/ntfs/mft_scan.rs'),
  @('crates/import-core/src/parallel_enum/ntfs/mod.rs', 'path_reconstruction', 'crates/import-core/src/parallel_enum/ntfs/path_reconstruction.rs'),
  @('crates/import-core/src/import_pipeline/mod.rs', 'context', 'crates/import-core/src/import_pipeline/context.rs'),
  @('crates/import-core/src/import_pipeline/phases/mod.rs', 'enumerate', 'crates/import-core/src/import_pipeline/phases/enumerate.rs'),
  @('crates/import-core/src/import_pipeline/phases/mod.rs', 'finalize', 'crates/import-core/src/import_pipeline/phases/finalize.rs'),
  @('crates/import-core/src/import_pipeline/partition/mod.rs', 'candidates', 'crates/import-core/src/import_pipeline/partition/candidates.rs'),
  @('crates/evidence-access/src/file_service/metadata/mod.rs', 'source_routing', 'crates/evidence-access/src/file_service/metadata/source_routing/mod.rs'),
  @('crates/evidence-access/src/file_service/viewer/range/mod.rs', 'api', 'crates/evidence-access/src/file_service/viewer/range/api.rs'),
  @('crates/app-services/src/artifact_service.rs', 'persistence', 'crates/app-services/src/artifact_service/persistence.rs'),
  @('crates/app-services/src/graph_service.rs', 'source_aggregation', 'crates/app-services/src/graph_service/source_aggregation.rs'),
  @('crates/app-services/src/correlation/graph.rs', 'snapshot', 'crates/app-services/src/correlation/graph/snapshot.rs'),
  @('crates/app-services/src/entity_resolution/cross_case/mod.rs', 'matching', 'crates/app-services/src/entity_resolution/cross_case/matching.rs'),
  @('crates/app-services/src/rule_pack/engine/mod.rs', 'execution', 'crates/app-services/src/rule_pack/engine/execution.rs'),
  @('crates/analysis-core/src/analysis_service/extraction/browser.rs', 'chromium', 'crates/analysis-core/src/analysis_service/extraction/browser/chromium.rs'),
  @('crates/analysis-core/src/analysis_service/extraction/browser.rs', 'firefox', 'crates/analysis-core/src/analysis_service/extraction/browser/firefox.rs'),
  @('crates/analysis-core/src/analysis_service/extraction/browser.rs', 'profile', 'crates/analysis-core/src/analysis_service/extraction/browser/profile.rs'),
  @('crates/analysis-core/src/analysis_service/extraction/browser.rs', 'records', 'crates/analysis-core/src/analysis_service/extraction/browser/records.rs'),
  @('crates/analysis-core/src/analysis_service/extraction/browser.rs', 'sqlite', 'crates/analysis-core/src/analysis_service/extraction/browser/sqlite.rs'),
  @('crates/analysis-core/src/analysis_service/extraction/registry/mod.rs', 'context', 'crates/analysis-core/src/analysis_service/extraction/registry/context.rs'),
  @('crates/analysis-core/src/analysis_service/extraction/registry/mod.rs', 'dispatch', 'crates/analysis-core/src/analysis_service/extraction/registry/dispatch.rs'),
  @('crates/analysis-core/src/analysis_service/extraction/registry/mod.rs', 'extractors', 'crates/analysis-core/src/analysis_service/extraction/registry/extractors/mod.rs'),
  @('crates/analysis-core/src/analysis_service/extraction/mod.rs', 'registry_preload', 'crates/analysis-core/src/analysis_service/extraction/registry_preload.rs'),
  @('crates/analysis-core/src/analysis_service/extraction/registry/mod.rs', 'warnings', 'crates/analysis-core/src/analysis_service/extraction/registry/warnings.rs'),
  @('crates/analysis-core/src/analysis_service/extraction/registry/extractors/mod.rs', 'amcache', 'crates/analysis-core/src/analysis_service/extraction/registry/extractors/amcache.rs'),
  @('crates/analysis-core/src/analysis_service/extraction/registry/extractors/mod.rs', 'ntuser', 'crates/analysis-core/src/analysis_service/extraction/registry/extractors/ntuser.rs'),
  @('crates/analysis-core/src/analysis_service/extraction/registry/extractors/mod.rs', 'sam', 'crates/analysis-core/src/analysis_service/extraction/registry/extractors/sam.rs'),
  @('crates/analysis-core/src/analysis_service/extraction/registry/extractors/mod.rs', 'security', 'crates/analysis-core/src/analysis_service/extraction/registry/extractors/security.rs'),
  @('crates/analysis-core/src/analysis_service/extraction/registry/extractors/mod.rs', 'software', 'crates/analysis-core/src/analysis_service/extraction/registry/extractors/software.rs'),
  @('crates/analysis-core/src/analysis_service/extraction/registry/extractors/mod.rs', 'system', 'crates/analysis-core/src/analysis_service/extraction/registry/extractors/system.rs'),
  @('crates/analysis-core/src/analysis_service/extraction/registry/extractors/mod.rs', 'usrclass', 'crates/analysis-core/src/analysis_service/extraction/registry/extractors/usrclass.rs'),
  @('crates/analysis-core/src/analysis_service/extraction/summary/linux.rs', 'mapping', 'crates/analysis-core/src/analysis_service/extraction/summary/linux/mapping.rs'),
  @('crates/analysis-core/src/analysis_service/extraction/summary/registry.rs', 'structured', 'crates/analysis-core/src/analysis_service/extraction/summary/registry/structured.rs'),
  @('crates/evidence-access/src/datasource_service/lvm.rs', 'diagnostics', 'crates/evidence-access/src/datasource_service/lvm/diagnostics.rs'),
  @('crates/evidence-access/src/datasource_service/lvm.rs', 'discovery', 'crates/evidence-access/src/datasource_service/lvm/discovery.rs'),
  @('crates/evidence-access/src/datasource_service/lvm.rs', 'expansion', 'crates/evidence-access/src/datasource_service/lvm/expansion.rs'),
  @('crates/evidence-access/src/datasource_service/lvm.rs', 'model', 'crates/evidence-access/src/datasource_service/lvm/model.rs'),
  @('crates/evidence-access/src/datasource_service/lvm.rs', 'source_identity', 'crates/evidence-access/src/datasource_service/lvm/source_identity.rs'),
  @('crates/source-kernel/src/partition_probe/probe.rs', 'gpt', 'crates/source-kernel/src/partition_probe/probe/gpt.rs'),
  @('crates/app-services/src/governance/scoring.rs', 'benchmark_gate', 'crates/app-services/src/governance/scoring/benchmark_gate.rs'),
  @('crates/app-services/src/governance/scoring.rs', 'contributions', 'crates/app-services/src/governance/scoring/contributions.rs'),
  @('crates/app-services/src/governance/scoring.rs', 'correlation_gate', 'crates/app-services/src/governance/scoring/correlation_gate.rs'),
  @('crates/app-services/src/governance/scoring.rs', 'fixture_gate', 'crates/app-services/src/governance/scoring/fixture_gate.rs'),
  @('crates/app-services/src/governance/scoring.rs', 'gate_status', 'crates/app-services/src/governance/scoring/gate_status.rs'),
  @('crates/app-services/src/governance/scoring.rs', 'release_gates', 'crates/app-services/src/governance/scoring/release_gates.rs'),
  @('crates/app-services/src/governance/scoring.rs', 'scorecard', 'crates/app-services/src/governance/scoring/scorecard.rs'),
  @('crates/app-services/src/governance/scoring.rs', 'security_gate', 'crates/app-services/src/governance/scoring/security_gate.rs'),
  @('crates/import-core/src/native_processing_service.rs', 'execution', 'crates/import-core/src/native_processing_service/execution.rs'),
  @('crates/structure-runtime/src/structure_runtime/mod.rs', 'coordinator_work', 'crates/structure-runtime/src/structure_runtime/coordinator_work.rs'),
  @('crates/structure-runtime/src/structure_runtime/mod.rs', 'workers', 'crates/structure-runtime/src/structure_runtime/workers.rs'),
  @('crates/app-services/src/notebook_service/mod.rs', 'citation_operations', 'crates/app-services/src/notebook_service/citation_operations.rs'),
  @('crates/app-services/src/notebook_service/mod.rs', 'dto_conversion', 'crates/app-services/src/notebook_service/dto_conversion.rs'),
  @('crates/app-services/src/notebook_service/mod.rs', 'entry_operations', 'crates/app-services/src/notebook_service/entry_operations.rs'),
  @('crates/app-services/src/notebook_service/mod.rs', 'investigation_step_operations', 'crates/app-services/src/notebook_service/investigation_step_operations.rs'),
  @('crates/app-services/src/report/mod.rs', 'document', 'crates/app-services/src/report/document.rs'),
  @('crates/app-services/src/report/mod.rs', 'error', 'crates/app-services/src/report/error.rs'),
  @('crates/app-services/src/report/mod.rs', 'export', 'crates/app-services/src/report/export.rs'),
  @('crates/app-services/src/report/mod.rs', 'history', 'crates/app-services/src/report/history.rs'),
  @('crates/app-services/src/report/mod.rs', 'saving', 'crates/app-services/src/report/saving.rs')
)

$parentCache = @{}
foreach ($entry in $moduleManifest) {
  $parent = $entry[0]
  $moduleName = $entry[1]
  $child = $entry[2]
  $childPath = Join-Path $repoRoot $child
  if (-not (Test-Path -LiteralPath $childPath -PathType Leaf)) {
    $errors.Add("missing Stage 4 capability module: $child")
    continue
  }
  if (-not $parentCache.ContainsKey($parent)) {
    $parentPath = Join-Path $repoRoot $parent
    if (-not (Test-Path -LiteralPath $parentPath -PathType Leaf)) {
      $errors.Add("missing Stage 4 module owner: $parent")
      continue
    }
    $parentCache[$parent] = Get-MaskedRust (Read-StrictUtf8 $parentPath)
  }
  if (-not (Test-ModuleDeclaration $parentCache[$parent] $moduleName)) {
    $errors.Add("Stage 4 capability module is not wired by its owner: $parent -> $moduleName")
  }
}

$metadata = Invoke-RustGuardCargoMetadata -RepoRoot $repoRoot
foreach ($packageName in @('app-services', 'analysis-core', 'analysis-plugins', 'emulation-services', 'structure-runtime')) {
  $packages = @($metadata.packages | Where-Object { $_.name -ceq $packageName })
  if ($packages.Count -ne 1) {
    $errors.Add("cargo metadata must contain exactly one $packageName package; found $($packages.Count)")
    continue
  }
  foreach ($dependency in @($packages[0].dependencies)) {
    if (Test-ForbiddenTauriDependency ([string]$dependency.name)) {
      $alias = if ([string]::IsNullOrWhiteSpace([string]$dependency.rename)) {
        ''
      } else {
        " alias=$($dependency.rename)"
      }
      $errors.Add("$packageName must not depend on Tauri runtime crates: $($dependency.name)$alias")
    }
  }
}

$serviceRoots = @(
  (Join-Path $repoRoot 'crates/app-services/src'),
  (Join-Path $repoRoot 'crates/analysis-core/src'),
  (Join-Path $repoRoot 'crates/analysis-plugins/src'),
  (Join-Path $repoRoot 'crates/emulation-services/src'),
  (Join-Path $repoRoot 'crates/import-core/src'),
  (Join-Path $repoRoot 'crates/source-reconstruction/src'),
  (Join-Path $repoRoot 'crates/structure-runtime/src')
)
$serviceFiles = foreach ($serviceRoot in $serviceRoots) {
  Get-ChildItem -LiteralPath $serviceRoot -Recurse -File -Filter '*.rs'
}
$serviceMaskedSources = (
  $serviceFiles |
    Sort-Object -Property FullName |
    ForEach-Object { Get-MaskedRust (Read-StrictUtf8 $_.FullName) }
) -join "`n"

if ($serviceMaskedSources -cmatch '\btauri(?:::|_)|\bAppHandle\b|\bEmitter\b') {
  $errors.Add('app-services, analysis-core, and analysis-plugins must remain independent from the Tauri runtime')
}

if ($serviceMaskedSources -match '\bsource_reconstruction\s*::\s*(structure_runtime|evidence_lineage)\b') {
  $errors.Add('structure execution and lineage callers must reference the structure-runtime owner')
}
foreach ($relativePath in @(
  'crates/source-reconstruction/src/structure_runtime/mod.rs',
  'crates/source-reconstruction/src/evidence_lineage.rs',
  'crates/app-services/src/structure_run_service.rs',
  'crates/app-services/src/structure_run_control_service.rs',
  'crates/app-services/src/structure_run_query_service.rs',
  'crates/app-services/src/structure_import_service.rs',
  'crates/app-services/src/evidence_lineage_service.rs'
)) {
  if (Test-Path -LiteralPath (Join-Path $repoRoot $relativePath)) {
    $errors.Add("structure-runtime implementation has an additional owner: $relativePath")
  }
}

Assert-NoModuleReferencesUnder `
  'crates/ceph-reconstruction/src/ceph_reconstruction' `
  @('analysis_service', 'file_service', 'derived_source_service') `
  'Ceph reconstruction is a lower-level capability and must not depend on higher-level orchestration'
Assert-NoModuleReferencesUnder `
  'crates/analysis-core/src/analysis_service' `
  @('derived_source_service') `
  'Analysis must not depend on derived-source orchestration'
Assert-NoModuleReferencesUnder `
  'crates/evidence-access/src/file_service' `
  @('derived_source_service') `
  'File services must not depend on derived-source orchestration'

Assert-MaskedPattern `
  'crates/source-reconstruction/src/derived_source_service/materialization.rs' `
  '\bceph_reconstruction\b' `
  'derived_source_service must retain the native Ceph materialization use case'
Assert-MaskedPattern `
  'crates/import-core/src/source_processing/artifact_execution.rs' `
  '\banalysis_service\b' `
  'native artifact execution must delegate through analysis_service'
Assert-MaskedPattern `
  'crates/import-core/src/native_processing_service/graph.rs' `
  '\bGraphRepo\b' `
  'native graph projection must retain the existing graph repository'

$moduleBaseline = Read-StrictUtf8 (
  Join-Path $repoRoot 'scripts/baselines/rust-module-size-baseline.csv'
)
if ($moduleBaseline -match '(?m)^crates/app-services/') {
  $errors.Add('Stage 4 requires zero app-services module-size baseline debt')
}

$functionBaseline = Read-StrictUtf8 (
  Join-Path $repoRoot 'scripts/baselines/rust-function-size-baseline.csv'
)
if ($functionBaseline -match '(?m)^crates/app-services/') {
  $errors.Add('Stage 4 requires zero app-services function-size baseline debt')
}

foreach ($relativePath in @(
  'crates/import-core/src/parallel_enum/coordinator.rs',
  'crates/import-core/src/parallel_enum/partition_work.rs',
  'crates/import-core/src/parallel_enum/ntfs/mft_scan.rs'
)) {
  $masked = Get-MaskedRust (Read-StrictUtf8 (Join-Path $repoRoot $relativePath))
  if ($masked -match '\bpar_iter\b|\binto_par_iter\b|\brayon::') {
    $errors.Add("evidence-image I/O module must remain serial: $relativePath")
  }
}

$importMasked = (
  Get-ChildItem -LiteralPath (Join-Path $repoRoot 'crates/import-core/src/import_pipeline') `
    -Recurse -File -Filter '*.rs' |
    ForEach-Object { Get-MaskedRust (Read-StrictUtf8 $_.FullName) }
) -join "`n"
if ($importMasked -notmatch 'pub\s+trait\s+ImportEventSink' -or
    $importMasked -notmatch 'struct\s+NoopImportEventSink') {
  $errors.Add('import_pipeline must retain its Tauri-free ImportEventSink boundary')
}

Assert-MaskedPattern `
  'crates/evidence-access/src/file_service/metadata/source_routing/browse.rs' `
  '\bGlobalFileId\b' `
  'file_service source routing must resolve source-scoped file identifiers'
Assert-MaskedPattern `
  'crates/evidence-access/src/file_service/viewer/range/api.rs' `
  '\bMAX_RANGE_LENGTH\b' `
  'file viewer range reads must retain the bounded MAX_RANGE_LENGTH clamp'
Assert-MaskedPattern `
  'crates/evidence-access/src/file_service/viewer/preview_bytes.rs' `
  'length\s*\.\s*min\s*\(\s*transport::dto::MAX_VIEWER_RANGE_LENGTH\s*\)' `
  'public preview byte reads must clamp unvalidated lengths to MAX_VIEWER_RANGE_LENGTH'
Assert-MaskedPattern `
  'crates/evidence-access/src/file_service/viewer/media.rs' `
  '\.\s*min\s*\(\s*transport::dto::MAX_VIEWER_RANGE_LENGTH\s*\)' `
  'public media range reads must clamp unvalidated lengths to MAX_VIEWER_RANGE_LENGTH'

$artifactExtraction = Get-MaskedRust (
  Read-StrictUtf8 (
    Join-Path $repoRoot 'crates/app-services/src/artifact_service/extraction.rs'
  )
)
foreach ($pattern in @(
  'PARALLEL_EXTRACTION_BATCH_SIZE\s*:\s*usize\s*=\s*2',
  'candidates\s*\.\s*chunks\s*\(\s*PARALLEL_EXTRACTION_BATCH_SIZE\s*\)',
  'map\s*\(\s*\|file\|\s*prepare_extraction\s*\(\s*file\s*,\s*&file_reader\s*\)\s*\)',
  'prepared\s*\.\s*into_par_iter\s*\(\s*\)',
  'collect\s*::\s*<\s*Vec\s*<\s*_\s*>\s*>\s*\(\s*\)'
)) {
  if ($artifactExtraction -notmatch $pattern) {
    $errors.Add('parallel artifact extraction must use bounded serial evidence reads before CPU-only Rayon work')
    break
  }
}

Assert-MaskedPattern `
  'crates/app-services/src/artifact_service/persistence.rs' `
  'if\s+let\s+Err\s*\(\s*error\s*\)\s*=\s*populate_artifact_graph' `
  'artifact graph population must remain a non-fatal import side effect'

$correlationMasked = (
  Get-ChildItem -LiteralPath (Join-Path $repoRoot 'crates/app-services/src/correlation') `
    -Recurse -File -Filter '*.rs' |
    ForEach-Object { Get-MaskedRust (Read-StrictUtf8 $_.FullName) }
) -join "`n"
if ($correlationMasked -notmatch '\bsource_object_id\b') {
  $errors.Add('correlation must retain the sourceObjectId bridge')
}

if ($errors.Count -gt 0) {
  Write-Error "Stage 4 service boundary guard failed:`n$($errors -join "`n")"
}

Write-Host 'Stage 4 service boundary guard passed'
