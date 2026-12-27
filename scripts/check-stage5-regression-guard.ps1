param()

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$repoRoot = Resolve-Path (Join-Path $PSScriptRoot '..')
$mcpHandlerPath = Join-Path $repoRoot 'apps/desktop/src-tauri/src/mcp_host/handler.rs'
$mcpContextPath = Join-Path $repoRoot 'apps/desktop/src-tauri/src/mcp_host/context.rs'
$stagingRepoPath = Join-Path $repoRoot 'crates/persistence-source/src/repositories/staging_repo.rs'
$workspaceManifestPath = Join-Path $repoRoot 'Cargo.toml'
$desktopManifestPath = Join-Path $repoRoot 'apps/desktop/src-tauri/Cargo.toml'

foreach ($path in @(
    $mcpHandlerPath,
    $mcpContextPath,
    $stagingRepoPath,
    $workspaceManifestPath,
    $desktopManifestPath
  )) {
  if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
    throw "Required Stage 5 regression guard input is missing: $path"
  }
}

$mcpHandler = Get-Content -LiteralPath $mcpHandlerPath -Raw -Encoding UTF8
$mcpContext = Get-Content -LiteralPath $mcpContextPath -Raw -Encoding UTF8
$stagingRepo = Get-Content -LiteralPath $stagingRepoPath -Raw -Encoding UTF8
$workspaceManifest = Get-Content -LiteralPath $workspaceManifestPath -Raw -Encoding UTF8
$desktopManifest = Get-Content -LiteralPath $desktopManifestPath -Raw -Encoding UTF8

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

Assert-NotMatches `
  -Content ($workspaceManifest + "`n" + $desktopManifest) `
  -Pattern 'mcp-client' `
  -Message 'The application dependency graph must contain only the embedded MCP host'

foreach ($pattern in @(
    'disable_allowed_hosts\(\)',
    'max_request_body_bytes\s*=\s*64\s*\*\s*1024',
    'legacy_session_mode\s*=\s*false'
  )) {
  Assert-Matches `
    -Content $mcpHandler `
    -Pattern $pattern `
    -Message "MCP HTTP host boundary is missing expected configuration: $pattern"
}

foreach ($pattern in @(
    'State\(cases\):\s*State<CaseSessionReader>',
    'cases\.current\(\)',
    'request\.extensions_mut\(\)\.insert\(case\)',
    'CaseContext'
  )) {
  Assert-Matches `
    -Content $mcpContext `
    -Pattern $pattern `
    -Message "MCP case context is missing expected boundary: $pattern"
}

Assert-Matches `
  -Content $mcpHandler `
  -Pattern 'from_fn_with_state\([\s\S]{0,100}super::context::bind_case' `
  -Message 'MCP HTTP requests must pass through the local case boundary'

foreach ($pattern in @(
    'INSERT\s+OR\s+IGNORE\s+INTO\s+main\.file_entries',
    'INSERT\s+OR\s+IGNORE\s+INTO\s+main\.artifacts',
    'INSERT\s+OR\s+IGNORE\s+INTO\s+main\.timeline_events'
  )) {
  Assert-NotMatches `
    -Content $stagingRepo `
    -Pattern $pattern `
    -Message "Staging merge-to-main must not silently suppress conflicts with: $pattern"
}

Assert-NotMatches `
  -Content $stagingRepo `
  -Pattern 'INSERT\s+INTO\s+main\.file_entries' `
  -Message 'Staging enumeration merge must not write SQLite file details'

foreach ($pattern in @(
    'INSERT\s+(OR\s+\w+\s+)?INTO\s+main\.artifacts',
    'INSERT\s+(OR\s+\w+\s+)?INTO\s+main\.timeline_events'
  )) {
  Assert-NotMatches `
    -Content $stagingRepo `
    -Pattern $pattern `
    -Message "Staging analysis merge must not write artifacts/timeline to SQLite: $pattern"
}

Write-Host 'Stage 5 regression guard passed: MCP HTTP and active-case boundaries, staging conflict visibility, and source-detail storage'
