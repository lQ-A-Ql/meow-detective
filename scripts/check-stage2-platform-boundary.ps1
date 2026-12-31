param([switch]$SelfTest)

$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
$strictUtf8 = New-Object System.Text.UTF8Encoding($false, $true)
$errors = New-Object System.Collections.Generic.List[string]

function Read-StrictUtf8([string]$Path) {
  $bytes = [System.IO.File]::ReadAllBytes($Path)
  if ($bytes.Length -ge 3 -and $bytes[0] -eq 0xEF -and $bytes[1] -eq 0xBB -and $bytes[2] -eq 0xBF) {
    throw "UTF-8 BOM is not allowed: $Path"
  }
  return $strictUtf8.GetString($bytes)
}

function Test-ReadySourceBatchRoute([string]$Content) {
  $compact = [regex]::Replace($Content, '\s+', '')
  foreach ($required in @(
    'open_ready_source_connections_with(case_conn,case_root,case_id,SourceWriteSession::open_registered_with_storage,)',
    'open_ready_source_connections_with(case_conn,case_root,case_id,SourceReadSession::open_registered_with_storage,)',
    'letsources=super::ready_data_sources(case_conn,case_id)?;',
    'persistence_source::publication::verify_registered_catalog(case_conn,case_root,case_id,&source.id,)',
    'letconnection=open(case_root,&source.id,&storage)?;'
  )) {
    if (-not $compact.Contains($required)) { return $false }
  }
  return $true
}

$nativePublicationRequirements = @(
  'super::require_capture(transaction, &record.identity.capture)?',
  'storage.platform != record.platform',
  'lease.with_case_fence(case, |case|',
  'lease.with_source_fence(&mut control, |control|',
  'lease.validate()?',
  'case.with_immediate_tx(|transaction|',
  'control.with_immediate_tx(|source_transaction|',
  'persistence_source::control::bind_generation_if_current('
)

function Test-NativePublicationRoute([string]$Content) {
  $compact = [regex]::Replace($Content, '\s+', '')
  foreach ($required in $nativePublicationRequirements) {
    if (-not $compact.Contains([regex]::Replace($required, '\s+', ''))) { return $false }
  }
  return $compact.Contains('lease.with_case_fence(case,|case|{lease.with_source_fence(&mutcontrol,|control|{case.with_immediate_tx(|transaction|{')
}

if ($SelfTest) {
  $source = Read-StrictUtf8 (Join-Path $repoRoot 'crates/source-kernel/src/source_db/ready.rs')
  if (-not (Test-ReadySourceBatchRoute $source)) { throw 'Current ready-source batch route is invalid' }
  foreach ($required in @(
    'super::ready_data_sources(case_conn, case_id)?',
    'SourceWriteSession::open_registered_with_storage',
    'SourceReadSession::open_registered_with_storage',
    'persistence_source::publication::verify_registered_catalog(',
    'open(case_root, &source.id, &storage)?'
  )) {
    if (Test-ReadySourceBatchRoute $source.Replace($required, 'removed_admission')) {
      throw "Stage 2 source-route self-test accepted a missing boundary: $required"
    }
  }
  $publication = Read-StrictUtf8 (Join-Path $repoRoot 'crates/import-core/src/bitlocker_catalog_service/publication.rs')
  if (-not (Test-NativePublicationRoute $publication)) { throw 'Current native publication route is invalid' }
  foreach ($required in $nativePublicationRequirements) {
    if (Test-NativePublicationRoute $publication.Replace($required, 'removed_admission')) {
      throw "Stage 2 native publication self-test accepted a missing boundary: $required"
    }
  }
  if (Test-NativePublicationRoute $publication.Replace('lease.with_case_fence(case, |case|', 'lease.with_case_fence(case, |case| { unfenced(); }')) {
    throw 'Stage 2 native publication self-test accepted source writes outside the case fence'
  }
  Write-Host 'Stage 2 source-route and native publication self-tests passed'
  exit 0
}

$requiredPaths = @(
  'crates/analysis-core/src/analysis_service/capability.rs',
  'crates/analysis-core/src/analysis_service/platforms/mod.rs',
  'crates/analysis-core/src/analysis_service/platforms/windows.rs',
  'crates/analysis-core/src/analysis_service/platforms/linux.rs',
  'crates/analysis-core/src/analysis_service/platforms/source.rs',
  'crates/analysis-core/src/analysis_service/use_cases/mod.rs',
  'crates/analysis-core/src/analysis_service/use_cases/source.rs',
  'crates/analysis-core/src/analysis_service/candidates.rs',
  'crates/analysis-core/src/analysis_service/extraction/linux.rs',
  'crates/structure-runtime/src/native_processing_service/artifact_categories.rs',
  'crates/structure-runtime/src/native_processing_service/admission.rs',
  'crates/import-core/src/bitlocker_catalog_service/publication.rs',
  'crates/app-services/src/report/document.rs',
  'crates/source-kernel/src/source_db/ready.rs',
  'crates/app-services/src/case_overview/artifact_family_platform.rs'
)

foreach ($relativePath in $requiredPaths) {
  $absolutePath = Join-Path $repoRoot $relativePath
  if (-not (Test-Path -LiteralPath $absolutePath -PathType Leaf)) {
    $errors.Add("missing Stage 2 platform module: $relativePath")
  }
}

$serviceRoots = @(
  (Join-Path $repoRoot 'crates/app-services/src'),
  (Join-Path $repoRoot 'crates/analysis-core/src'),
  (Join-Path $repoRoot 'crates/emulation-services/src'),
  (Join-Path $repoRoot 'crates/import-core/src'),
  (Join-Path $repoRoot 'crates/source-reconstruction/src'),
  (Join-Path $repoRoot 'crates/structure-runtime/src'),
  (Join-Path $repoRoot 'crates/source-kernel/src')
)
$nativeWriteRoutes = @{
  'crates/structure-runtime/src/native_processing_service/admission.rs' = @(
    'sources.case_id(&source_id)? != case_id',
    'storage.import_state != "ready"',
    'DataSourcePlatform::from_storage_str(Some(&storage.platform))?',
    'if !request.kind.supports(platform)',
    'super::artifact_categories::artifact_extraction_categories(platform).is_some()',
    'source_kernel::source_runtime::binding_for_scope(&request.scope)',
    'SourcePublicationLease::acquire_verified_scope(scope.clone())?'
  )
  'crates/import-core/src/bitlocker_catalog_service/publication.rs' = $nativePublicationRequirements
}
foreach ($serviceRoot in $serviceRoots) {
  foreach ($file in Get-ChildItem -LiteralPath $serviceRoot -Recurse -File -Filter '*.rs') {
    $content = Read-StrictUtf8 $file.FullName
    $relative = $file.FullName.Substring($repoRoot.Length + 1).Replace('\', '/')
    if ($content -match '\bImportTargetPlatformDto\b') {
      $errors.Add("app-services depends on transport platform DTO: $relative")
    }
    if ($nativeWriteRoutes.ContainsKey($relative)) {
      foreach ($required in $nativeWriteRoutes[$relative]) {
        if (-not $content.Contains($required)) {
          $errors.Add("native source writer is missing its explicit admission: $relative -> $required")
        }
      }
      if ($relative -ceq 'crates/import-core/src/bitlocker_catalog_service/publication.rs' -and
          -not (Test-NativePublicationRoute $content)) {
        $errors.Add('native source publication must keep source and case commits inside both publication fences')
      }
    }
    if (-not ($relative.StartsWith('crates/app-services/src/source_db') -or
              $relative.StartsWith('crates/source-kernel/src/source_db') -or
              $nativeWriteRoutes.ContainsKey($relative)) -and
        $content.Contains('open_registered_source_db(')) {
      $errors.Add("investigator-facing service bypasses the typed ready-source route: $relative")
    }
  }
}

$analysisCommandPath = Join-Path $repoRoot 'apps/desktop/src-tauri/src/commands/analysis_commands.rs'
if (Test-Path -LiteralPath $analysisCommandPath -PathType Leaf) {
  $analysisCommandParts = New-Object System.Collections.Generic.List[string]
  $analysisCommandParts.Add((Read-StrictUtf8 $analysisCommandPath))
  $analysisCommandDirectory = Join-Path $repoRoot 'apps/desktop/src-tauri/src/commands/analysis_commands'
  if (Test-Path -LiteralPath $analysisCommandDirectory -PathType Container) {
    foreach ($analysisFile in Get-ChildItem -LiteralPath $analysisCommandDirectory -Recurse -File -Filter '*.rs') {
      $analysisCommandParts.Add((Read-StrictUtf8 $analysisFile.FullName))
    }
  }
  $analysisCommand = $analysisCommandParts -join "`n"
  foreach ($forbidden in @(
    'DataSourceRepo',
    'analysis_source_platform',
    'ensure_categories_match_source_platform',
    'is_linux_analysis_category',
    'resolve_data_source_platform',
    'select_evidence_scan_categories',
    'open_registered_source_db',
    'run_targeted_evidence_scan',
    'extract_system_info_for_case',
    'classify_files_by_metadata',
    'analysis_service::run_analysis_extraction'
  )) {
    if ($analysisCommand.Contains($forbidden)) {
      $errors.Add("analysis command retains platform business logic: $forbidden")
    }
  }
  foreach ($required in @(
    'analysis_service::get_source_system_info('
  )) {
    if (-not $analysisCommand.Contains($required)) {
      $errors.Add("analysis command is missing a thin service delegation: $required")
    }
  }
  foreach ($required in @(
    'pub fn run_plugin_extraction(',
    'PluginRunRequest',
    'AnalysisService::new()',
    'structure_runs::reference_response('
  )) {
    if (-not $analysisCommand.Contains($required)) {
      $errors.Add("plugin extraction command is missing its bounded delegation: $required")
    }
  }
  if ($analysisCommand.Contains('analysis_task_jobs::') -or
      $analysisCommand.Contains('run_source_analysis_extraction_execution')) {
    $errors.Add('plugin extraction command must submit a structure run through the analysis capability')
  }
  foreach ($forbidden in @(
    'pub async fn run_analysis_extraction(',
    'pub async fn run_evidence_classification(',
    'pub async fn classify_files(',
    'pub async fn run_android_analysis(',
    'pub async fn run_kubernetes_cluster_analysis(',
    'request.categories',
    'request.browser_password'
  )) {
    if ($analysisCommand.Contains($forbidden)) {
      $errors.Add("analysis commands expose a native manual-extraction override: $forbidden")
    }
  }
}

$commandHandlerPath = Join-Path $repoRoot 'apps/desktop/src-tauri/src/command_handler.rs'
if (Test-Path -LiteralPath $commandHandlerPath -PathType Leaf) {
  $commandHandler = Read-StrictUtf8 $commandHandlerPath
  if (-not $commandHandler.Contains('run_plugin_extraction,')) {
    $errors.Add('desktop command handler is missing the plugin extraction entry')
  }
  if ($commandHandler -match '\b(run_analysis_extraction|run_evidence_classification|classify_files|run_android_analysis|run_kubernetes_cluster_analysis)\s*,') {
    $errors.Add('desktop command handler retains a native manual-extraction entry')
  }
}

$analysisSourceUseCasePath = Join-Path $repoRoot 'crates/analysis-core/src/analysis_service/use_cases/source.rs'
if (Test-Path -LiteralPath $analysisSourceUseCasePath -PathType Leaf) {
  $analysisSourceUseCase = Read-StrictUtf8 $analysisSourceUseCasePath
  $compactAnalysisSource = [regex]::Replace($analysisSourceUseCase, '\s+', '')
  if ($compactAnalysisSource -notmatch 'open_ready_source_read_only_by_id\(case_conn,case_root,case_id,data_source_id,?\)\?') {
    $errors.Add('analysis source use case bypasses ready/platform routing: open_ready_source_read_only_by_id(case_conn, case_root, case_id, data_source_id)?')
  }
}

$evidencePolicyPath = Join-Path $repoRoot 'crates/analysis-core/src/analysis_service/platforms/evidence.rs'
if (Test-Path -LiteralPath $evidencePolicyPath -PathType Leaf) {
  $evidencePolicy = Read-StrictUtf8 $evidencePolicyPath
  foreach ($required in @(
    'evidence_summary_category_allowed',
    'platform != DataSourcePlatform::Windows',
    'use run_analysis_extraction for Linux'
  )) {
    if (-not $evidencePolicy.Contains($required)) {
      $errors.Add("analysis evidence policy is missing platform isolation: $required")
    }
  }
}

$candidateSummaryPath = Join-Path $repoRoot 'crates/analysis-core/src/analysis_service/candidates/summary.rs'
if (Test-Path -LiteralPath $candidateSummaryPath -PathType Leaf) {
  $candidateSummary = Read-StrictUtf8 $candidateSummaryPath
  foreach ($required in @(
    'platform: DataSourcePlatform',
    'evidence_summary_category_allowed(platform, definition.category)?'
  )) {
    if (-not $candidateSummary.Contains($required)) {
      $errors.Add("evidence summary is not scoped to the persisted platform: $required")
    }
  }
}

$candidateCommonPath = Join-Path $repoRoot 'crates/analysis-core/src/analysis_service/candidates/common.rs'
if (Test-Path -LiteralPath $candidateCommonPath -PathType Leaf) {
  $candidateCommon = Read-StrictUtf8 $candidateCommonPath
  if ($candidateCommon -match 'super::windows|windows::') {
    $errors.Add('platform-neutral candidate discovery depends directly on Windows rules')
  }
}

$importPhasesPath = Join-Path $repoRoot 'crates/import-core/src/import_pipeline/phases.rs'
if (Test-Path -LiteralPath $importPhasesPath -PathType Leaf) {
  $importPhases = Read-StrictUtf8 $importPhasesPath
  foreach ($forbidden in @(
    'lvm_discovery_sources_for_case',
    'expand_lvm_pool_candidates_with_sources'
  )) {
    if ($importPhases.Contains($forbidden)) {
      $errors.Add("ordinary import pipeline can aggregate LVM PVs across sources: $forbidden")
    }
  }
  if (-not $importPhases.Contains('platform: ctx.import_config.platform')) {
    $errors.Add('post-import analysis does not receive the persisted data-source platform')
  }
}

$extractorPolicyPath = Join-Path $repoRoot 'crates/structure-runtime/src/native_processing_service/artifact_categories.rs'
if (Test-Path -LiteralPath $extractorPolicyPath -PathType Leaf) {
  $extractorPolicy = Read-StrictUtf8 $extractorPolicyPath
  foreach ($required in @(
    'DataSourcePlatform::Windows => Some(&[',
    'DataSourcePlatform::Linux => Some(&["LinuxArtifacts"])',
    'DataSourcePlatform::Android | domain::DataSourcePlatform::Unknown => None'
  )) {
    if (-not $extractorPolicy.Contains($required)) {
      $errors.Add("post-import extractor policy is not fail-closed by platform: $required")
    }
  }
}

$relativePath = 'crates/structure-runtime/src/native_processing_service/artifacts.rs'
$absolutePath = Join-Path $repoRoot $relativePath
if (Test-Path -LiteralPath $absolutePath -PathType Leaf) {
  $content = Read-StrictUtf8 $absolutePath
  foreach ($required in @(
    'let mut analysis = AnalysisInput::new(',
    'super::artifact_categories::selected(request.kind, analysis.platform())',
    'analysis_service::run_bound_analysis(&mut analysis, extraction,'
  )) {
    if (-not $content.Contains($required)) {
      $errors.Add("native artifact execution bypasses its bound platform input: $relativePath ($required)")
    }
  }
  if ($content.Contains('artifact_service::create_registry()')) {
    $errors.Add("native artifact execution constructs a Windows registry directly: $relativePath")
  }
} else {
  $errors.Add("native artifact execution is missing: $relativePath")
}

$reportSourceAnalysisPath = Join-Path $repoRoot 'crates/app-services/src/report/document.rs'
if (Test-Path -LiteralPath $reportSourceAnalysisPath -PathType Leaf) {
  $reportSourceAnalysis = Read-StrictUtf8 $reportSourceAnalysisPath
  foreach ($required in @(
    'source_db::ready_data_sources',
    'DataSourcePlatform::parse_explicit',
    'persistence_source::runtime::open_source_generation_read_only',
    'require_projection_complete'
  )) {
    if (-not $reportSourceAnalysis.Contains($required)) {
      $errors.Add("case report analysis is missing source/platform isolation: $required")
    }
  }
  if ($reportSourceAnalysis.Contains('DataSourceRepo')) {
    $errors.Add('case report analysis duplicates the shared ready-source repository policy')
  }
}

$realSampleTestPath = Join-Path $repoRoot 'apps/desktop/src-tauri/tests/dual_source_import.rs'
$realSampleGatePath = Join-Path $repoRoot 'scripts/check-stage2-real-sample-isolation.ps1'
foreach ($requiredPath in @($realSampleTestPath, $realSampleGatePath)) {
  if (-not (Test-Path -LiteralPath $requiredPath -PathType Leaf)) {
    $relative = $requiredPath.Substring($repoRoot.Length + 1).Replace('\', '/')
    $errors.Add("missing Stage 2 real-sample isolation surface: $relative")
  }
}
if ((Test-Path -LiteralPath $realSampleTestPath -PathType Leaf)) {
  $realSampleTest = Read-StrictUtf8 $realSampleTestPath
  foreach ($required in @(
    'FORENSICS_STAGE2_WINDOWS_E01',
    'FORENSICS_STAGE2_LINUX_E01',
    'real_samples_import_into_isolated_source_databases_serially',
    'real_samples_remain_isolated_when_linux_imports_first'
  )) {
    if (-not $realSampleTest.Contains($required)) {
      $errors.Add("Stage 2 real-sample regression is missing marker: $required")
    }
  }
  if ($realSampleTest -match '[A-Za-z]:\\') {
    $errors.Add('Stage 2 real-sample regression hard-codes a private fixture path')
  }
}
if ((Test-Path -LiteralPath $realSampleGatePath -PathType Leaf)) {
  $realSampleGate = Read-StrictUtf8 $realSampleGatePath
  foreach ($required in @('-RequireFixtures', "'both'", '--test-threads=1')) {
    if (-not $realSampleGate.Contains($required)) {
      $errors.Add("Stage 2 real-sample gate is missing explicit behavior: $required")
    }
  }
}

$familyPlatformPath = Join-Path $repoRoot 'crates/app-services/src/case_overview/artifact_family_platform.rs'
if (Test-Path -LiteralPath $familyPlatformPath -PathType Leaf) {
  $familyPlatform = Read-StrictUtf8 $familyPlatformPath
  foreach ($required in @(
    '"LinuxJournal"',
    '"LinuxMysqlFinding"',
    'ArtifactFamilyPlatform::Unknown'
  )) {
    if (-not $familyPlatform.Contains($required)) {
      $errors.Add("Case overview platform classification is incomplete: $required")
    }
  }
}

$sourceDbPath = Join-Path $repoRoot 'crates/source-kernel/src/source_db.rs'
if (Test-Path -LiteralPath $sourceDbPath -PathType Leaf) {
  $sourceDb = Read-StrictUtf8 $sourceDbPath
  foreach ($required in @(
    'open_ready_source_by_id',
    'open_ready_source_read_only_by_id',
    'ready_source_reads',
    'open_ready_source_connections',
    'open_ready_source_connections_read_only'
  )) {
    if (-not $sourceDb.Contains($required)) {
      $errors.Add("source database facade does not expose the ready-state-isolated route: $required")
    }
  }
}

$readySourcePath = Join-Path $repoRoot 'crates/source-kernel/src/source_db/ready.rs'
if (Test-Path -LiteralPath $readySourcePath -PathType Leaf) {
  $readySource = Read-StrictUtf8 $readySourcePath
  foreach ($required in @(
    'pub fn open_ready_source_by_id(',
    'pub fn open_ready_source_connections(',
    'pub fn open_ready_source_connections_read_only(',
    'let sources = super::ready_data_sources(case_conn, case_id)?;',
    '.find_by_id_with_storage(case_id, data_source_id)?',
    'eq_ignore_ascii_case("ready")',
    'DataSourcePlatform::parse_explicit(&storage.platform)'
  )) {
    if (-not $readySource.Contains($required)) {
      $errors.Add("ready-source route is missing a fail-closed check: $required")
    }
  }
  if (-not (Test-ReadySourceBatchRoute $readySource)) {
    $errors.Add('ready-source batch route must validate ready sources and publication before opening the captured storage')
  }
  foreach ($required in @(
    'pub fn open_reconstruction_source_for_write_by_id(',
    'let storage = source_storage_for_case(case_conn, case_id, data_source_id)?;',
    'let platform = validate_reconstruction_storage(data_source_id, &storage)?;'
  )) {
    if (-not $readySource.Contains($required)) {
      $errors.Add("reconstruction writer is missing typed source admission: $required")
    }
  }
} else {
  $errors.Add('missing typed ready-source route: crates/source-kernel/src/source_db/ready.rs')
}

foreach ($relativePath in @(
  'crates/app-services/src/query_sources.rs',
  'crates/app-services/src/graph_service/source_aggregation.rs',
  'crates/app-services/src/correlation/graph/snapshot.rs',
  'crates/app-services/src/case_service/metrics.rs',
  'crates/evidence-access/src/file_service/data_sources.rs',
  'crates/evidence-access/src/file_service/metadata/source_routing/browse.rs',
  'crates/app-services/src/search_service/case_search/source.rs',
  'crates/source-kernel/src/step_recorder.rs'
)) {
  $absolutePath = Join-Path $repoRoot $relativePath
  if (Test-Path -LiteralPath $absolutePath -PathType Leaf) {
    $content = Read-StrictUtf8 $absolutePath
    if (-not $content.Contains('open_ready_source_connections(') -and
        -not $content.Contains('open_ready_source_connections_read_only(') -and
        -not $content.Contains('ready_source_reads(') -and
        -not $content.Contains('ready_data_sources(')) {
      $errors.Add("case-wide aggregation bypasses the shared ready-source router: $relativePath")
    }
    if ($content -match 'import_state\s*==\s*"failed"') {
      $errors.Add("case-wide aggregation still treats non-failed partial sources as readable: $relativePath")
    }
  }
}

foreach ($route in @(
  @{ Path = 'crates/app-services/src/artifact_service/family_facets.rs'; Call = 'source_db::verified_ready_sources(' },
  @{ Path = 'crates/app-services/src/timeline_service/sources.rs'; Call = 'source_db::verified_ready_sources(' },
  @{ Path = 'crates/app-services/src/timeline_service/fjall.rs'; Call = 'super::sources::source_ids(case_conn, case_root, case_id, query.batch_id)' },
  @{ Path = 'crates/app-services/src/timeline_service/facets/mod.rs'; Call = 'super::sources::source_ids(case_conn, case_root, case_id, request.batch_id.as_deref())' }
)) {
  $content = Read-StrictUtf8 (Join-Path $repoRoot $route.Path)
  if (-not $content.Contains($route.Call) -or
      $content.Contains('source_db::ready_data_sources(') -or
      $content -match 'import_state\s*==\s*"failed"') {
    $errors.Add("native aggregation must verify derived catalog publication: $($route.Path)")
  }
}

$aggregationDelegates = @(
  @{ Path = 'crates/app-services/src/artifact_service/aggregation/pagination.rs'; Call = 'QuerySources::new(' },
  @{ Path = 'crates/app-services/src/graph_service/pagination.rs'; Call = 'QuerySources::new(' },
  @{ Path = 'crates/app-services/src/graph_service/case_graph/traversal.rs'; Call = 'QuerySources::new(' },
  @{ Path = 'crates/app-services/src/artifact_service/aggregation.rs'; Call = 'Ok(get_artifact_rows_page_for_case(' },
  @{ Path = 'crates/app-services/src/timeline_service/pagination.rs'; Call = 'super::fjall::query(case_conn, case_root, case_id, query)' },
  @{ Path = 'crates/app-services/src/search_service/case_search.rs'; Call = 'use source::current_sources;' },
  @{ Path = 'crates/app-services/src/search_service/case_search/cursor.rs'; Call = 'current_sources(' },
  @{ Path = 'crates/app-services/src/search_service/case_search/offset.rs'; Call = 'current_sources(' }
)
foreach ($delegate in $aggregationDelegates) {
  $path = Join-Path $repoRoot $delegate.Path
  if (-not (Test-Path -LiteralPath $path -PathType Leaf) -or
      -not (Read-StrictUtf8 $path).Contains($delegate.Call)) {
    $errors.Add("case-wide aggregation lost its ready-source delegation: $($delegate.Path)")
  }
}

$reportDocument = Read-StrictUtf8 (Join-Path $repoRoot 'crates/app-services/src/report/document.rs')
foreach ($required in @('ReportSummaryAccumulator', 'artifact_list_by_source_bounded')) {
  if (-not $reportDocument.Contains($required)) {
    $errors.Add("report does not read published source summaries: $required")
  }
}
foreach ($forbidden in @('load_full_timeline_for_case', 'get_artifact_rows_for_case', 'collect_file_entries')) {
  if ($reportDocument.Contains($forbidden)) {
    $errors.Add("report summary reads raw detail rows: $forbidden")
  }
}

$frontendFilesTypePath = Join-Path $repoRoot 'frontend/src/types/files.ts'
if (Test-Path -LiteralPath $frontendFilesTypePath -PathType Leaf) {
  $frontendFilesType = Read-StrictUtf8 $frontendFilesTypePath
  if ($frontendFilesType -notmatch "ImportTargetPlatform\s*=\s*'windows'\s*\|\s*'linux'") {
    $errors.Add('frontend import platform type is not restricted to windows | linux')
  }
  if ($frontendFilesType -match 'platform\?\s*:\s*ImportTargetPlatform') {
    $errors.Add('frontend import request platform is optional')
  }
}

$analysisStorePath = Join-Path $repoRoot 'frontend/src/stores/analysis-store.ts'
$analysisWorkspacePath = Join-Path $repoRoot 'frontend/src/features/analysis/components/AnalysisWorkspace.tsx'
foreach ($path in @($analysisStorePath, $analysisWorkspacePath)) {
  if ((Test-Path -LiteralPath $path -PathType Leaf) -and (Read-StrictUtf8 $path).Contains('activePlatformView')) {
    $relative = $path.Substring($repoRoot.Length + 1).Replace('\', '/')
    $errors.Add("frontend retains redundant platform-view state: $relative")
  }
}

if (Test-Path -LiteralPath $analysisWorkspacePath -PathType Leaf) {
  $analysisWorkspaceLines = (Read-StrictUtf8 $analysisWorkspacePath).Split("`n").Count
  if ($analysisWorkspaceLines -gt 500) {
    $errors.Add("analysis workspace exceeds the frontend component limit: $analysisWorkspaceLines lines")
  }
}

foreach ($relativePath in @(
  'frontend/src/features/analysis/components/WindowsAnalysisView.tsx',
  'frontend/src/features/analysis/components/LinuxAnalysisView.tsx',
  'frontend/src/features/analysis/types.ts'
)) {
  $absolutePath = Join-Path $repoRoot $relativePath
  if (-not (Test-Path -LiteralPath $absolutePath -PathType Leaf)) {
    $errors.Add("missing platform-scoped frontend analysis module: $relativePath")
    continue
  }
  if ($relativePath.EndsWith('View.tsx') -and (Read-StrictUtf8 $absolutePath).Contains('@/stores/')) {
    $errors.Add("platform view imports global store directly: $relativePath")
  }
}

foreach ($relativePath in @(
  'crates/analysis-core/src/analysis_service/candidates.rs',
  'crates/analysis-core/src/analysis_service/extraction/linux.rs'
)) {
  $absolutePath = Join-Path $repoRoot $relativePath
  if (-not (Test-Path -LiteralPath $absolutePath -PathType Leaf)) {
    continue
  }
  $lineCount = (Read-StrictUtf8 $absolutePath).Split("`n").Count
  if ($lineCount -gt 200) {
    $errors.Add("Stage 2 facade exceeds 200 lines: $relativePath ($lineCount)")
  }
}

if ($errors.Count -gt 0) {
  throw ("Stage 2 platform boundary guard failed:`n- " + ($errors -join "`n- "))
}

Write-Host 'Stage 2 platform boundary guard passed: domain platform, thin command, symmetric analyzers, and facades are locked'
