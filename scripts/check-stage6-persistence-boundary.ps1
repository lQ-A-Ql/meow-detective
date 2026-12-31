param([switch]$SelfTest)

$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'lib/RustGuard.Common.ps1')
$strictUtf8 = New-Object System.Text.UTF8Encoding($false, $true)
$errors = New-Object System.Collections.Generic.List[string]

function Read-StrictUtf8([string]$Path) {
  $bytes = [System.IO.File]::ReadAllBytes($Path)
  if ($bytes.Length -ge 3 -and $bytes[0] -eq 0xEF -and $bytes[1] -eq 0xBB -and $bytes[2] -eq 0xBF) {
    throw "UTF-8 BOM is not allowed: $Path"
  }
  return $strictUtf8.GetString($bytes)
}

function Assert-ManifestLacksDependency([string]$RelativePath, [string]$Dependency) {
  $absolutePath = Join-Path $repoRoot $RelativePath
  if (-not (Test-Path -LiteralPath $absolutePath -PathType Leaf)) {
    $errors.Add("missing manifest: $RelativePath")
    return
  }
  $pattern = '(?m)^\s*' + [regex]::Escape($Dependency) + '(\s*\.\w+\s*)?='
  if ((Read-StrictUtf8 $absolutePath) -match $pattern) {
    $errors.Add("$RelativePath must not declare a $Dependency dependency")
  }
}

function Get-WorkspaceDependencyManifests {
  $manifests = New-Object System.Collections.Generic.List[string]
  foreach ($root in @('crates', 'apps')) {
    $absoluteRoot = Join-Path $repoRoot $root
    if (-not (Test-Path -LiteralPath $absoluteRoot -PathType Container)) {
      continue
    }
    foreach ($owner in Get-ChildItem -LiteralPath $absoluteRoot -Directory) {
      $candidates = @(Join-Path $owner.FullName 'Cargo.toml')
      foreach ($child in Get-ChildItem -LiteralPath $owner.FullName -Directory) {
        $candidates += Join-Path $child.FullName 'Cargo.toml'
      }
      foreach ($candidate in $candidates) {
        if (Test-Path -LiteralPath $candidate -PathType Leaf) {
          $manifests.Add($candidate)
        }
      }
    }
  }
  return $manifests
}

function Assert-SingleFjallDependencyOwner {
  $pattern = '(?m)^\s*persistence-fjall(\s*\.\w+\s*)?='
  $offenders = New-Object System.Collections.Generic.List[string]
  foreach ($manifest in Get-WorkspaceDependencyManifests) {
    $relative = $manifest.Substring($repoRoot.Length + 1).Replace('\', '/')
    if ($relative -ieq 'crates/persistence-source/Cargo.toml') {
      continue
    }
    if ((Read-StrictUtf8 $manifest) -match $pattern) {
      $offenders.Add($relative)
    }
  }
  if ($offenders.Count -gt 0) {
    $errors.Add('only crates/persistence-source/Cargo.toml may declare a persistence-fjall dependency; offenders: ' + ($offenders -join ', '))
  }
}

function Assert-NoRustReference([string]$RelativeRoot, [string]$Pattern, [string]$Message) {
  $absoluteRoot = Join-Path $repoRoot $RelativeRoot
  if (-not (Test-Path -LiteralPath $absoluteRoot -PathType Container)) {
    return
  }
  foreach ($file in Get-ChildItem -LiteralPath $absoluteRoot -Recurse -File -Filter '*.rs') {
    if ((Read-StrictUtf8 $file.FullName) -match $Pattern) {
      $relative = $file.FullName.Substring($repoRoot.Length + 1).Replace('\', '/')
      $errors.Add("${Message}: $relative")
    }
  }
}

function Test-NamespacedSourceOpen(
  [string]$Code,
  [string[]]$Roots,
  [string]$Modules,
  [string]$Openers
) {
  $namespaces = New-Object System.Collections.Generic.List[string]
  foreach ($root in $Roots) { $namespaces.Add($root) }
  for ($namespaceIndex = 0; $namespaceIndex -lt $namespaces.Count; $namespaceIndex++) {
    $prefix = [regex]::Escape($namespaces[$namespaceIndex])
    if ([regex]::IsMatch($Code, '\b' + $prefix + '\s*::\s*' + $Modules + $Openers + '\b')) {
      return $true
    }
    foreach ($alias in [regex]::Matches($Code, '\b(?:use|extern\s+crate)\s+' + $prefix + '(?:\s*::\s*(?:connection|control|database))*\s+as\s+(?<name>[A-Za-z_][A-Za-z0-9_]*)\s*;')) {
      if (-not $namespaces.Contains($alias.Groups['name'].Value)) {
        $namespaces.Add($alias.Groups['name'].Value)
      }
    }
    foreach ($group in [regex]::Matches($Code, '\buse\s+' + $prefix + '\s*::\s*' + $Modules + '\{(?<body>[^;]*)\}\s*;')) {
      $body = $group.Groups['body'].Value
      if ([regex]::IsMatch($body, '\b' + $Openers + '\b')) { return $true }
      foreach ($alias in [regex]::Matches($body, '\b(?:self|connection|control|database)\s+as\s+(?<name>[A-Za-z_][A-Za-z0-9_]*)')) {
        if (-not $namespaces.Contains($alias.Groups['name'].Value)) {
          $namespaces.Add($alias.Groups['name'].Value)
        }
      }
      foreach ($module in [regex]::Matches($body, '(?:^|[,\{])\s*(?<name>connection|control|database)\s*(?=[,\}]|$)')) {
        if (-not $namespaces.Contains($module.Groups['name'].Value)) {
          $namespaces.Add($module.Groups['name'].Value)
        }
      }
    }
    foreach ($module in [regex]::Matches($Code, '\buse\s+' + $prefix + '\s*::\s*' + $Modules + '(?<name>connection|control|database)\s*;')) {
      if (-not $namespaces.Contains($module.Groups['name'].Value)) {
        $namespaces.Add($module.Groups['name'].Value)
      }
    }
    if ([regex]::IsMatch($Code, '\buse\s+' + $prefix + '\s*::\s*' + $Modules + '\*\s*;') -and
        [regex]::IsMatch($Code, '\b' + $Openers + '\s*\(')) {
      return $true
    }
  }
  return $false
}

function Test-UntrackedSourceOpen([string]$RelativePath, [string]$Content) {
  $sourceOwners = @(
    'crates/persistence-source/src/control/database.rs',
    'crates/persistence-source/src/control/opening.rs',
    'crates/persistence-source/src/control/connections.rs'
  )
  $code = [Stage0.RustGuardLexicalMasker]::Mask($Content)
  if ($sourceOwners -cnotcontains $RelativePath) {
    if (Test-NamespacedSourceOpen $code @('persistence_sqlite') '(?:connection\s*::\s*)?' '(?:open_existing_source_read_only|open_existing_source|open_or_create_source)') {
      return $true
    }
  }
  $roots = @('persistence_source')
  if ($RelativePath.StartsWith('crates/persistence-source/src/', [System.StringComparison]::Ordinal)) {
    $roots += @('crate', 'super')
  }
  $modules = '(?:(?:control|database)\s*::\s*)*'
  if ($sourceOwners -cnotcontains $RelativePath) {
    if (Test-NamespacedSourceOpen $code $roots $modules '(?:open_or_create|open_existing|open_read_only)') {
      return $true
    }
  }
  # These existing owners open disposable queue/staging databases, never source.db lifecycle sessions.
  $mechanicsOwners = $sourceOwners + @(
    'crates/persistence-source/src/directory_queue.rs',
    'crates/persistence-source/src/staging/policy.rs',
    'crates/persistence-source/src/staging/session.rs',
    'crates/persistence-source/src/repositories/staging_repo.rs',
    'crates/persistence-source/src/test_fixtures/wal_observation.rs'
  )
  if ($mechanicsOwners -cnotcontains $RelativePath) {
    if (Test-NamespacedSourceOpen $code $roots $modules 'open_database') { return $true }
  }
  return $false
}

$trackedSourceOpenRequirements = @(
  'super::connections::open_tracked(path,true,super::database::open_or_create)',
  'super::connections::open_tracked(path,false,super::database::open_existing)',
  'super::connections::open_tracked(path,false,super::database::open_read_only)',
  'super::identity::configure_source_identity_raw(&connection,source_id)?;',
  'super::generation::configure_source_fjall_raw(&connection,path)?;'
)
$trackedSourcePinRequirements = @(
  'letpin=ConnectionPin::acquire(path)?;',
  'letconnection=open(path)?;',
  'connection.create_scalar_function(',
  'move|_|Ok(pin.keep_alive())'
)

function Test-TrackedSourceOpenRoute([string]$Opening, [string]$Connections) {
  $openingCode = [regex]::Replace([Stage0.RustGuardLexicalMasker]::Mask($Opening), '\s+', '')
  $openingCode = [regex]::Replace($openingCode, ',\)', ')')
  $connectionCode = [regex]::Replace([Stage0.RustGuardLexicalMasker]::Mask($Connections), '\s+', '')
  foreach ($required in $trackedSourceOpenRequirements) {
    if (-not $openingCode.Contains($required)) { return $false }
  }
  foreach ($required in $trackedSourcePinRequirements) {
    if (-not $connectionCode.Contains($required)) { return $false }
  }
  return $connectionCode.IndexOf('letpin=ConnectionPin::acquire(path)?;') -lt
    $connectionCode.IndexOf('letconnection=open(path)?;')
}

function Assert-TrackedSourceConnections {
  foreach ($manifest in Get-WorkspaceDependencyManifests) {
    $sourceRoot = Join-Path (Split-Path -Parent $manifest) 'src'
    if (-not (Test-Path -LiteralPath $sourceRoot -PathType Container)) { continue }
    foreach ($file in Get-ChildItem -LiteralPath $sourceRoot -Recurse -File -Filter '*.rs') {
      $relative = $file.FullName.Substring($repoRoot.Length + 1).Replace('\', '/')
      if (Test-UntrackedSourceOpen $relative (Read-StrictUtf8 $file.FullName)) {
        $errors.Add("source SQL connections must use persistence-source tracked openers: $relative")
      }
    }
  }
  $opening = Read-StrictUtf8 (Join-Path $repoRoot 'crates/persistence-source/src/control/opening.rs')
  $connections = Read-StrictUtf8 (Join-Path $repoRoot 'crates/persistence-source/src/control/connections.rs')
  if (-not (Test-TrackedSourceOpenRoute $opening $connections)) {
    $errors.Add('source SQL factories must retain open_tracked, source identity, generation binding, and the connection lifetime pin')
  }
}

function Assert-SharedSourceStoreOpeners {
  $allowed = @(
    'crates/persistence-source/src/runtime/registry.rs'
  )
  foreach ($root in @('crates', 'apps')) {
    $absoluteRoot = Join-Path $repoRoot $root
    if (-not (Test-Path -LiteralPath $absoluteRoot -PathType Container)) { continue }
    foreach ($file in Get-ChildItem -LiteralPath $absoluteRoot -Recurse -File -Filter '*.rs') {
      $relative = $file.FullName.Substring($repoRoot.Length + 1).Replace('\', '/')
      if ($relative.StartsWith('crates/persistence-fjall/')) { continue }
      if ($relative.StartsWith('crates/persistence-source/tests/')) { continue }
      if ($allowed -ccontains $relative) { continue }
      if ((Read-StrictUtf8 $file.FullName) -match '\bopen_shared_source_store\b') {
        $errors.Add("shared source stores must open through the persistence-source runtime registry: $relative")
      }
    }
  }
}

function Invoke-TrackedSourceSelfTest {
  $path = 'crates/example/src/source.rs'
  $cases = @(
    @{ Code = 'persistence_sqlite::open_existing_source(path)?;'; Reject = $true },
    @{ Code = 'persistence_sqlite::connection::open_existing_source_read_only(path)?;'; Reject = $true },
    @{ Code = 'use persistence_sqlite::{open_or_create_source as source}; source(path)?;'; Reject = $true },
    @{ Code = 'use persistence_sqlite::connection::{open_existing_source};'; Reject = $true },
    @{ Code = 'use persistence_sqlite as db; db::open_existing_source(path)?;'; Reject = $true },
    @{ Code = 'use persistence_sqlite::{connection as db}; db::open_existing_source(path)?;'; Reject = $true },
    @{ Code = 'use persistence_sqlite::{self as db}; use db::{open_existing_source as source}; source(path)?;'; Reject = $true },
    @{ Code = 'use persistence_sqlite::*; open_existing_source(path)?;'; Reject = $true },
    @{ Code = '// persistence_sqlite::open_existing_source(path)'; Reject = $false },
    @{ Code = 'let note = r#"persistence_sqlite::open_existing_source(path)"#;'; Reject = $false },
    @{ Code = 'persistence_sqlite::open_existing(case_path)?;'; Reject = $false },
    @{ Code = 'rusqlite::Connection::open(evidence_path)?;'; Reject = $false },
    @{ Code = 'persistence_source::control::opening::open_source_database_read_only(path)?;'; Reject = $false },
    @{ Code = 'use persistence_sqlite::connection as db; db::open_existing_source(path)?;'; Reject = $true },
    @{ Code = 'persistence_source::control::database::open_read_only(path)?;'; Reject = $true },
    @{ Code = 'persistence_source::control::database::open_existing(path)?;'; Reject = $true },
    @{ Code = 'persistence_source::control::database::open_or_create(path)?;'; Reject = $true },
    @{ Code = 'persistence_source::control::database::open_database(path, flags)?;'; Reject = $true },
    @{ Code = 'use persistence_source::control::database as db; db::open_read_only(path)?;'; Reject = $true },
    @{ Code = 'use persistence_source::{control::{database as db}}; db::open_existing(path)?;'; Reject = $true },
    @{ Code = 'use persistence_source::control::database; database::open_or_create(path)?;'; Reject = $true },
    @{ Code = 'use persistence_source::control::{database}; database::open_read_only(path)?;'; Reject = $true },
    @{ Code = 'use persistence_source as source; use source::control as control; use control::database as db; db::open_existing(path)?;'; Reject = $true },
    @{ Code = 'use persistence_source::control::database::{open_existing as open}; open(path)?;'; Reject = $true },
    @{ Code = 'use persistence_source::control::database::*; open_read_only(path)?;'; Reject = $true },
    @{ Code = '// persistence_source::control::database::open_read_only(path)'; Reject = $false },
    @{ Code = 'let note = r#"persistence_source::control::database::open_existing(path)"#;'; Reject = $false },
    @{ Code = 'SourceReadSession::open_registered(case, root, id)?;'; Reject = $false },
    @{ Code = 'SourceWriteSession::open_or_create(root, id)?;'; Reject = $false }
  )
  foreach ($case in $cases) {
    if ((Test-UntrackedSourceOpen $path $case.Code) -ne $case.Reject) {
      throw "tracked source connection self-test failed: $($case.Code)"
    }
  }
  foreach ($allowed in @('crates/persistence-source/src/control/database.rs', 'crates/persistence-source/src/control/opening.rs', 'crates/persistence-source/src/control/connections.rs')) {
    foreach ($code in @('persistence_sqlite::open_existing_source(path)?;', 'super::database::open_existing(path)?;', 'crate::control::database::open_read_only(path)?;')) {
      if (Test-UntrackedSourceOpen $allowed $code) {
        throw "tracked source connection owner self-test failed: $allowed"
      }
    }
  }
  foreach ($path in @('crates/persistence-sqlite/src/connection.rs', 'crates/persistence-source/src/runtime/registry.rs', 'crates/persistence-source/src/session.rs')) {
    if (-not (Test-UntrackedSourceOpen $path 'persistence_sqlite::open_existing_source(path)?;')) {
      throw "tracked source connection self-test accepted a legacy opener in $path"
    }
  }
  foreach ($code in @('crate::control::database::open_existing(path)?;', 'super::database::open_read_only(path)?;', 'use super::database as db; db::open_or_create(path)?;')) {
    if (-not (Test-UntrackedSourceOpen 'crates/persistence-source/src/session.rs' $code)) {
      throw "tracked source connection self-test accepted an untracked internal opener: $code"
    }
  }
  foreach ($path in @('crates/persistence-source/src/directory_queue.rs', 'crates/persistence-source/src/staging/policy.rs', 'crates/persistence-source/src/staging/session.rs', 'crates/persistence-source/src/repositories/staging_repo.rs', 'crates/persistence-source/src/test_fixtures/wal_observation.rs')) {
    if (Test-UntrackedSourceOpen $path 'crate::control::database::open_database(queue_path, flags)?;') {
      throw "tracked source connection self-test rejected a queue/staging mechanic owner: $path"
    }
    if (-not (Test-UntrackedSourceOpen $path 'crate::control::database::open_existing(source_path)?;')) {
      throw "tracked source connection self-test accepted source lifecycle access in a queue/staging owner: $path"
    }
  }
  $opening = Read-StrictUtf8 (Join-Path $repoRoot 'crates/persistence-source/src/control/opening.rs')
  $connections = Read-StrictUtf8 (Join-Path $repoRoot 'crates/persistence-source/src/control/connections.rs')
  if (-not (Test-TrackedSourceOpenRoute $opening $connections)) { throw 'Current tracked source opener route is invalid' }
  $compactOpening = [regex]::Replace([regex]::Replace([Stage0.RustGuardLexicalMasker]::Mask($opening), '\s+', ''), ',\)', ')')
  $compactConnections = [regex]::Replace([Stage0.RustGuardLexicalMasker]::Mask($connections), '\s+', '')
  if (-not (Test-TrackedSourceOpenRoute $compactOpening $compactConnections)) {
    throw 'tracked source opener self-test compaction changed executable Rust'
  }
  foreach ($required in $trackedSourceOpenRequirements) {
    if (Test-TrackedSourceOpenRoute $compactOpening.Replace($required, 'removed_tracking') $connections) {
      throw "tracked source opener self-test accepted a missing boundary: $required"
    }
  }
  foreach ($required in $trackedSourcePinRequirements) {
    if (Test-TrackedSourceOpenRoute $opening $compactConnections.Replace($required, 'removed_pin')) {
      throw "tracked source pin self-test accepted a missing boundary: $required"
    }
  }
  $reordered = $compactConnections.Replace('letpin=ConnectionPin::acquire(path)?;letconnection=open(path)?;', 'letconnection=open(path)?;letpin=ConnectionPin::acquire(path)?;')
  if (Test-TrackedSourceOpenRoute $opening $reordered) {
    throw 'tracked source pin self-test accepted opening before lifetime admission'
  }
  Write-Host 'Stage 6 tracked source connection self-tests passed'
}

if ($SelfTest) {
  Invoke-TrackedSourceSelfTest
  return
}

Assert-ManifestLacksDependency 'crates/persistence-sqlite/Cargo.toml' 'persistence-fjall'
Assert-ManifestLacksDependency 'crates/persistence-sqlite/Cargo.toml' 'transport'
Assert-ManifestLacksDependency 'apps/desktop/src-tauri/Cargo.toml' 'persistence-fjall'
Assert-ManifestLacksDependency 'crates/app-services/Cargo.toml' 'persistence-fjall'
Assert-ManifestLacksDependency 'crates/analysis-core/Cargo.toml' 'persistence-fjall'
Assert-ManifestLacksDependency 'crates/emulation-services/Cargo.toml' 'persistence-fjall'
Assert-ManifestLacksDependency 'crates/import-core/Cargo.toml' 'persistence-fjall'
Assert-ManifestLacksDependency 'crates/source-reconstruction/Cargo.toml' 'persistence-fjall'
Assert-ManifestLacksDependency 'crates/structure-runtime/Cargo.toml' 'persistence-fjall'
Assert-SingleFjallDependencyOwner
Assert-TrackedSourceConnections
Assert-SharedSourceStoreOpeners

Assert-NoRustReference 'crates/persistence-sqlite/src' '\bpersistence_fjall\b' 'persistence-sqlite owns source detail storage'
Assert-NoRustReference 'crates/persistence-sqlite/tests' '\bpersistence_fjall\b' 'persistence-sqlite tests own source detail storage'
Assert-NoRustReference 'crates/app-services/src' '\bpersistence_fjall\b' 'app-services must consume the persistence-source::store facade'
Assert-NoRustReference 'crates/app-services/tests' '\bpersistence_fjall\b' 'app-services tests must consume the persistence-source::store facade'
Assert-NoRustReference 'crates/analysis-core/src' '\bpersistence_fjall\b' 'analysis-core must consume the persistence-source::store facade'
Assert-NoRustReference 'crates/analysis-core/tests' '\bpersistence_fjall\b' 'analysis-core tests must consume the persistence-source::store facade'
Assert-NoRustReference 'crates/emulation-services/src' '\bpersistence_fjall\b' 'emulation-services must consume the persistence-source::store facade'
Assert-NoRustReference 'crates/emulation-services/tests' '\bpersistence_fjall\b' 'emulation-services tests must consume the persistence-source::store facade'
Assert-NoRustReference 'crates/import-core/src' '\bpersistence_fjall\b' 'import-core must consume the persistence-source::store facade'
Assert-NoRustReference 'crates/import-core/tests' '\bpersistence_fjall\b' 'import-core tests must consume the persistence-source::store facade'
Assert-NoRustReference 'crates/source-reconstruction/src' '\bpersistence_fjall\b' 'source-reconstruction must consume the persistence-source::store facade'
Assert-NoRustReference 'crates/source-reconstruction/tests' '\bpersistence_fjall\b' 'source-reconstruction tests must consume the persistence-source::store facade'
Assert-NoRustReference 'crates/structure-runtime/src' '\bpersistence_fjall\b' 'structure-runtime must consume the persistence-source::store facade'
Assert-NoRustReference 'crates/structure-runtime/tests' '\bpersistence_fjall\b' 'structure-runtime tests must consume the persistence-source::store facade'
Assert-NoRustReference 'crates/persistence-sqlite/src' '\btransport\s*::' 'persistence-sqlite depends on the transport contract'
Assert-NoRustReference 'crates/persistence-sqlite/tests' '\btransport\s*::' 'persistence-sqlite tests depend on the transport contract'
Assert-NoRustReference 'crates' '\bpersistence_source\s*::\s*fjall\b' 'persistence_source::fjall facade has been removed; use persistence_source::store'
Assert-NoRustReference 'apps' '\bpersistence_source\s*::\s*fjall\b' 'persistence_source::fjall facade has been removed; use persistence_source::store'
foreach ($dir in @('crates/app-services/src', 'crates/analysis-core/src', 'crates/ceph-reconstruction/src', 'crates/emulation-services/src', 'crates/evidence-access/src', 'crates/evidence-lineage/src', 'crates/image-access/src', 'crates/import-core/src', 'crates/mcp-adapter/src', 'crates/reader-budget/src', 'crates/source-kernel/src', 'crates/source-reconstruction/src', 'crates/structure-runtime/src', 'apps/desktop/src-tauri/src')) {
  Assert-NoRustReference $dir '\blatest_source_version\b' 'source schema version checks must go through persistence-source::control::latest_source_schema_version'
  Assert-NoRustReference $dir '\bFjallStorageError\b' 'production crates must use persistence_source::store::StorageError instead of FjallStorageError'
  Assert-NoRustReference $dir '\btest_fixtures\b' 'persistence_source::store::test_fixtures is reserved for integration tests and forbidden in production src'
  Assert-NoRustReference $dir '\b(?:KeyspaceName|KeyPart|encode_key|decode_key|VersionedEnvelope|WriteAction|DatabaseConfig|WriteSessionConfig|SegmentLimits|SOURCE_GENERATION_MANIFEST_FILE|SOURCE_GENERATION_SEAL_FILE|timeline_projection_state_key|decode_timeline_projection_state)\b' 'raw Fjall KV primitives must stay encapsulated inside persistence-source::store'
}

foreach ($relativePath in @(
  'crates/persistence-source/src/detail/mod.rs',
  'crates/persistence-source/src/publication/mod.rs',
  'crates/persistence-source/src/control/mod.rs',
  'crates/persistence-source/src/store/mod.rs'
)) {
  if (-not (Test-Path -LiteralPath (Join-Path $repoRoot $relativePath) -PathType Leaf)) {
    $errors.Add("persistence-source is missing owned source storage: $relativePath")
  }
}

if (Test-Path -LiteralPath (Join-Path $repoRoot 'crates/persistence-sqlite/src/source_fjall.rs') -PathType Leaf) {
  $errors.Add('persistence-sqlite must not resurrect the source_fjall module')
}

$sourceManifestPath = Join-Path $repoRoot 'crates/persistence-source/Cargo.toml'
if ((Read-StrictUtf8 $sourceManifestPath) -notmatch '(?m)^\s*persistence-fjall(\s*\.\w+\s*)?=') {
  $errors.Add('persistence-source must own the persistence-fjall dependency')
}

$sourceLib = Read-StrictUtf8 (Join-Path $repoRoot 'crates/persistence-source/src/lib.rs')
if ($sourceLib -match '\bpub\s+mod\s+fjall\b') {
  $errors.Add('persistence-source must not expose a raw `pub mod fjall` facade; expose semantic APIs under `pub mod store`')
}
if ($sourceLib -notmatch '\bpub\s+mod\s+store\b') {
  $errors.Add('persistence-source must expose the semantic source storage facade as `pub mod store`')
}

if ($errors.Count -gt 0) {
  throw ("Stage 6 persistence boundary guard failed:`n- " + ($errors -join "`n- "))
}

Write-Host 'Stage 6 persistence boundary guard passed: persistence-source encapsulates Fjall behind persistence_source::store and tracked source SQL connections; persistence-sqlite remains the case-store boundary'
