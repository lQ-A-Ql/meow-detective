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
        $relative = $file.FullName.Substring($repoRoot.Length + 1).Replace('\', '/')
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

function Test-CapabilityBoundary {
  param(
    [string]$AppServicesLib,
    [string]$ImportLib,
    [string]$EvidenceLib
  )

  $AppServicesLib = Get-MaskedRust $AppServicesLib
  $ImportLib = Get-MaskedRust $ImportLib
  $EvidenceLib = Get-MaskedRust $EvidenceLib
  if ($AppServicesLib -match 'pub\s+use\s+image_access::e01_reader_cache' -or
      $AppServicesLib -match 'pub\s+mod\s+(?:file_service|import_pipeline|import_scheduler|source_runtime|mount_service)\s*;') {
    return $false
  }
  if ($ImportLib -notmatch 'pub\s+use\s+service::\{[^}]*ImportService') {
    return $false
  }
  if ($EvidenceLib -notmatch 'pub\s+use\s+service::EvidenceService') {
    return $false
  }
  return $true
}

function Test-IndirectInternalSource {
  param([string]$Content)
  return (Get-MaskedRust $Content) -match 'crate::(?:source_db|file_service)'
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

  $validImport = 'pub use service::{ImportRequest, ImportService, ImportSettings, ImportTask};'
  $validEvidence = 'pub use service::EvidenceService;'
  if (-not (Test-CapabilityBoundary 'pub mod import;' $validImport $validEvidence)) {
    throw 'Stage 4 self-test failed: valid capability API was rejected'
  }
  if (Test-CapabilityBoundary 'pub mod file_service;' $validImport $validEvidence) {
    throw 'Stage 4 self-test failed: whole-module facade was accepted'
  }
  if (Test-CapabilityBoundary 'pub mod import;' 'pub use service::ImportPlanner;' $validEvidence) {
    throw 'Stage 4 self-test failed: missing ImportService was accepted'
  }
  if (Test-CapabilityBoundary 'pub mod import;' $validImport 'pub use service::EvidencePlanner;') {
    throw 'Stage 4 self-test failed: missing EvidenceService was accepted'
  }
  if (-not (Test-CapabilityBoundary '// pub mod file_service;' $validImport $validEvidence)) {
    throw 'Stage 4 self-test failed: commented facade declaration was not masked'
  }
  if (Test-CapabilityBoundary 'pub mod import;' '// pub use service::{ImportService};' $validEvidence) {
    throw 'Stage 4 self-test failed: commented ImportService export was accepted'
  }
  if (Test-CapabilityBoundary 'pub mod import;' $validImport '// pub use service::EvidenceService;') {
    throw 'Stage 4 self-test failed: commented EvidenceService export was accepted'
  }
  if (-not (Test-IndirectInternalSource 'use crate::file_service;') -or
      (Test-IndirectInternalSource 'use source_kernel::source_db;') -or
      (Test-IndirectInternalSource '// use crate::source_db;')) {
    throw 'Stage 4 self-test failed: internal source dependency classification is incorrect'
  }

  Write-Host 'Stage 4 service boundary self-test passed'
}

if ($SelfTest) {
  Invoke-SelfTest
  exit 0
}

$facades = @(
  'crates/app-services/src/timeline_service.rs',
  'crates/app-services/src/import/mod.rs',
  'crates/app-services/src/evidence/mod.rs',
  'crates/evidence-access/src/file_service/mod.rs',
  'crates/app-services/src/artifact_service.rs',
  'crates/app-services/src/graph_service.rs',
  'crates/app-services/src/correlation/mod.rs',
  'crates/app-services/src/entity_resolution/mod.rs',
  'crates/analysis-core/src/analysis_service/extraction/browser.rs',
  'crates/analysis-core/src/analysis_service/extraction/registry/mod.rs',
  'crates/analysis-core/src/analysis_service/extraction/summary/linux.rs',
  'crates/analysis-core/src/analysis_service/extraction/summary/registry.rs',
  'crates/evidence-access/src/datasource_service/lvm.rs',
  'crates/app-services/src/case_overview/mod.rs',
  'crates/import-core/src/import_analysis/mod.rs',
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

$appServicesLib = Read-StrictUtf8 (Join-Path $repoRoot 'crates/app-services/src/lib.rs')
$serviceLib = Read-StrictUtf8 (Join-Path $repoRoot 'crates/app-services/src/import/mod.rs')
$evidenceLib = Read-StrictUtf8 (Join-Path $repoRoot 'crates/app-services/src/evidence/mod.rs')
if (-not (Test-CapabilityBoundary $appServicesLib $serviceLib $evidenceLib)) {
  $errors.Add('application capabilities must expose ImportService and EvidenceService without whole-module facades')
}

foreach ($file in Get-ChildItem -LiteralPath (Join-Path $repoRoot 'crates/app-services/src') -Recurse -File -Filter '*.rs') {
  $content = Read-StrictUtf8 $file.FullName
  if (Test-IndirectInternalSource $content) {
    $relative = $file.FullName.Substring($repoRoot.Length + 1).Replace('\', '/')
    $errors.Add("app-services internal module must depend on the owning crate directly: $relative")
  }
}

$metadata = Invoke-RustGuardCargoMetadata -RepoRoot $repoRoot
foreach ($packageName in @('app-services', 'case-operations', 'mcp-adapter', 'analysis-core', 'analysis-plugins', 'emulation-services', 'mount-services', 'structure-runtime', 'reader-budget', 'image-access', 'evidence-lineage', 'ceph-reconstruction')) {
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

$forbiddenProductionDeps = @{
  'reader-budget' = @('source-kernel', 'image-access', 'image-e01', 'fs-lvm', 'ceph-reconstruction')
  'source-kernel' = @('image-access', 'image-e01', 'fs-lvm', 'ceph-reconstruction')
  'ceph-reconstruction' = @('source-kernel', 'image-access', 'evidence-access')
  'evidence-lineage' = @('structure-runtime', 'source-reconstruction')
}
foreach ($package in $metadata.packages) {
  foreach ($dependency in $package.dependencies) {
    if ($dependency.kind -ceq 'dev') { continue }
    if ($dependency.name -ceq 'storage-test-support' -or
        $dependency.name -cin $forbiddenProductionDeps[$package.name]) {
      $errors.Add("$($package.name) production code must not depend on $($dependency.name)")
    }
  }
}

foreach ($packageName in @(
  'containers-bolt', 'evidence-access', 'source-kernel', 'analysis-core', 'analysis-plugins',
  'reader-budget', 'image-access', 'ceph-reconstruction', 'evidence-lineage',
  'emulation-services', 'mount-services', 'import-core', 'source-reconstruction', 'structure-runtime', 'case-operations', 'app-services'
)) {
  $package = @($metadata.packages | Where-Object { $_.name -ceq $packageName })
  if ($package.Count -ne 1) {
    $errors.Add("cargo metadata must contain exactly one $packageName package")
    continue
  }
  foreach ($dependency in @($package[0].dependencies)) {
    if ($dependency.name -ceq 'transport' -and $dependency.kind -cne 'dev') {
      $errors.Add("$packageName production code must not depend on transport")
    }
  }
}

$evidenceAccessPackage = @($metadata.packages | Where-Object { $_.name -ceq 'evidence-access' })
if ($evidenceAccessPackage.Count -eq 1) {
  foreach ($dependency in @($evidenceAccessPackage[0].dependencies)) {
    if ($dependency.kind -cne 'dev' -and $dependency.name -in @('artifacts-windows', 'artifacts-linux', 'artifacts-android', 'artifacts-browser')) {
      $errors.Add("evidence-access production code must not depend on platform artifact parser $($dependency.name)")
    }
  }
}

$sourceReconstructionPackage = @($metadata.packages | Where-Object { $_.name -ceq 'source-reconstruction' })
if ($sourceReconstructionPackage.Count -eq 1) {
  foreach ($dependency in @($sourceReconstructionPackage[0].dependencies)) {
    if ($dependency.kind -cne 'dev' -and $dependency.name -in @('evidence-emulation', 'artifacts-linux', 'evidence-mount', 'mount-services')) {
      $errors.Add("source-reconstruction production code must not depend on mount/emulation/platform crate $($dependency.name)")
    }
  }
}

$desktopPackage = @($metadata.packages | Where-Object { $_.name -ceq 'forensics-desktop' })
if ($desktopPackage.Count -eq 1) {
  foreach ($dependency in @($desktopPackage[0].dependencies)) {
    if ($dependency.kind -cne 'dev' -and $dependency.name -in @('fs-ntfs', 'image-inspection', 'persistence-source')) {
      $errors.Add("forensics-desktop production code must not depend on restricted crate $($dependency.name)")
    }
  }
}

foreach ($packageName in @('app-services', 'case-operations', 'mcp-adapter')) {
  $pkg = @($metadata.packages | Where-Object { $_.name -ceq $packageName })
  if ($pkg.Count -eq 1) {
    foreach ($dependency in @($pkg[0].dependencies)) {
      if ($dependency.kind -cne 'dev' -and $dependency.name -ceq 'image-inspection') {
        $errors.Add("$packageName production code must not depend on parser crate image-inspection")
      }
    }
  }
}

$serviceRoots = @(
  (Join-Path $repoRoot 'crates/case-operations/src'),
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
  $errors.Add('structure execution belongs to structure-runtime and lineage publication belongs to evidence-lineage')
}
foreach ($relativePath in @(
  'crates/source-reconstruction/src/structure_runtime/mod.rs',
  'crates/source-reconstruction/src/evidence_lineage.rs',
  'crates/structure-runtime/src/evidence_lineage.rs',
  'crates/app-services/src/structure_run_service.rs',
  'crates/app-services/src/structure_run_control_service.rs',
  'crates/app-services/src/structure_run_query_service.rs',
  'crates/app-services/src/structure_import_service.rs',
  'crates/app-services/src/evidence_lineage_service.rs'
)) {
  if (Test-Path -LiteralPath (Join-Path $repoRoot $relativePath)) {
    $errors.Add("structure or lineage implementation has an additional owner: $relativePath")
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
  'crates/structure-runtime/src/native_processing_service/artifacts.rs' `
  '\banalysis_service\s*::\s*run_bound_analysis\b' `
  'native artifact execution must delegate through analysis_service'
Assert-MaskedPattern `
  'crates/structure-runtime/src/native_processing_service/graph.rs' `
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
  'length\s*\.\s*min\s*\(\s*domain::evidence_io::MAX_FILE_RANGE_LENGTH\s*\)' `
  'public preview byte reads must clamp unvalidated lengths to MAX_FILE_RANGE_LENGTH'

foreach ($relativePath in @(
  'crates/app-services/src/artifact_service/registry.rs',
  'crates/app-services/src/artifact_service/extraction.rs',
  'crates/app-services/src/artifact_service/persistence.rs',
  'crates/app-services/src/analysis_service.rs',
  'crates/app-services/src/registry_browser_service.rs',
  'crates/app-services/src/plugin_loader.rs',
  'crates/app-services/src/plugin_action_service.rs',
  'crates/app-services/src/ceph_reconstruction.rs',
  'crates/app-services/src/cluster_service.rs',
  'crates/app-services/src/deleted_recovery.rs',
  'crates/app-services/src/derived_source_service.rs',
  'crates/app-services/src/emulation_bypass.rs',
  'crates/app-services/src/emulation_cow_reader.rs',
  'crates/app-services/src/emulation_efi_fallback.rs',
  'crates/app-services/src/emulation_ext4_repair.rs',
  'crates/app-services/src/emulation_fs_repair.rs',
  'crates/app-services/src/emulation_linux_bypass.rs',
  'crates/app-services/src/emulation_osdata.rs',
  'crates/source-kernel/src/storage_runtime.rs'
)) {
  if (Test-Path -LiteralPath (Join-Path $repoRoot $relativePath)) {
    $errors.Add("application service duplicates its capability owner: $relativePath")
  }
}

Assert-MaskedPattern `
  'crates/analysis-core/src/analysis_service/extraction/scheduler.rs' `
  '\bmax_in_flight_bytes\b' `
  'analysis scheduling must retain bounded prepared input memory'
Assert-MaskedPattern `
  'crates/analysis-core/src/analysis_service/use_cases/extraction.rs' `
  '\brun_bound_analysis\b' `
  'artifact extraction must enter through the bound analysis operation'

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
