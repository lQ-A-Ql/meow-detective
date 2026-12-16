# Requires -Version 5.1
<#
.SYNOPSIS
  Enforce the Stage 2 SQLite dependency and opaque-session boundary.
.DESCRIPTION
  Cargo metadata supplies every workspace dependency, including renamed,
  optional, target-specific, build and dev dependencies. Only the two storage
  owners and the two evidence SQLite parsers may depend on rusqlite.
  The shared Rust scanner covers src, build.rs and production target files,
  regardless of extension. Comments and Rust literals are masked before checks.
  Obvious public raw-handle exports are also rejected in the storage owners;
  compiler-negative session tests remain the authority for Rust visibility and
  sealed-capability reachability. No baseline or exception list is supported.
  -SelfTest uses synthetic metadata and files, and never starts Cargo.
#>
param([switch]$SelfTest)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
. (Join-Path $PSScriptRoot 'lib/RustGuard.Common.ps1')
$ownerNames = @('persistence-sqlite', 'persistence-source', 'artifacts-browser', 'artifacts-windows')
$storageNames = @('persistence-sqlite', 'persistence-source')

function Test-SqliteOwner {
  param([Parameter(Mandatory = $true)]$Package, [string]$Root = $repoRoot)
  $name = [string]$Package.name
  $path = Get-RustGuardRepositoryRelativePath -RepoRoot $Root -FullName ([string]$Package.manifest_path)
  return $ownerNames -ccontains $name -and $path -ceq "crates/$name/Cargo.toml"
}

function Get-SqliteWorkspacePackages {
  param([Parameter(Mandatory = $true)]$Metadata)
  $byId = New-RustGuardOrdinalDictionary
  foreach ($package in @($Metadata.packages)) { $byId.Add([string]$package.id, $package) }
  foreach ($member in @($Metadata.workspace_members)) {
    if (-not $byId.ContainsKey([string]$member)) { throw "Missing workspace package: $member" }
    $byId[[string]$member]
  }
}

function Get-SqliteDependencyViolations {
  param([Parameter(Mandatory = $true)]$Package, [string]$Root = $repoRoot)
  if ($Package.PSObject.Properties.Name -cnotcontains 'dependencies') {
    throw "Cargo metadata package has no dependency list: $($Package.name)"
  }
  if (Test-SqliteOwner -Package $Package -Root $Root) { return }
  foreach ($dependency in @($Package.dependencies)) {
    if ([string]$dependency.name -cne 'rusqlite') { continue }
    $kind = if ($null -eq $dependency.kind) { 'normal' } else { [string]$dependency.kind }
    $alias = if ($null -eq $dependency.rename) { 'rusqlite' } else { [string]$dependency.rename }
    $target = if ($null -eq $dependency.target) { 'all targets' } else { [string]$dependency.target }
    $path = Get-RustGuardRepositoryRelativePath -RepoRoot $Root -FullName ([string]$Package.manifest_path)
    "$path`: forbidden rusqlite $kind dependency (name=$alias; target=$target)"
  }
}

function Get-SqliteDriverNames {
  param([Parameter(Mandatory = $true)]$Package)
  $names = New-Object System.Collections.Generic.List[string]
  $names.Add('rusqlite')
  foreach ($dependency in @($Package.dependencies)) {
    if ([string]$dependency.name -ceq 'rusqlite' -and $null -ne $dependency.rename) {
      $alias = ([string]$dependency.rename).Replace('-', '_')
      if (-not $names.Contains($alias)) { $names.Add($alias) }
    }
  }
  return $names.ToArray()
}

function Get-SqliteRawNames {
  param([Parameter(Mandatory = $true)][AllowEmptyString()][string]$Code)
  $names = New-Object System.Collections.Generic.List[string]
  $names.Add('Connection')
  $names.Add('Transaction')
  # Follow imports and type aliases to a fixed point, including private alias chains.
  do {
    $changed = $false
    $pattern = '\b(?:' + (($names | ForEach-Object { [regex]::Escape($_) }) -join '|') + ')\s+as\s+(?<alias>(?:r#)?[A-Za-z_][A-Za-z0-9_]*)'
    foreach ($import in [regex]::Matches($Code, '\buse\s+[^;]+;')) {
      foreach ($match in [regex]::Matches($import.Value, $pattern)) {
        $alias = $match.Groups['alias'].Value -replace '^r#', ''
        if (-not $names.Contains($alias)) { $names.Add($alias); $changed = $true }
      }
    }
    $raw = '\b(?:' + (($names | ForEach-Object { [regex]::Escape($_) }) -join '|') + ')\b'
    foreach ($match in [regex]::Matches($Code, '\btype\s+(?<alias>(?:r#)?[A-Za-z_][A-Za-z0-9_]*)(?:\s*<[^;=]*>)?\s*=\s*(?<value>[^;]+);')) {
      if ($match.Groups['value'].Value -notmatch $raw) { continue }
      $alias = $match.Groups['alias'].Value -replace '^r#', ''
      if (-not $names.Contains($alias)) { $names.Add($alias); $changed = $true }
    }
  } while ($changed)
  return $names.ToArray()
}

function Get-SqliteDelimitedEnd {
  param([string]$Code, [int]$Start)
  $opening = $Code[$Start]
  $closing = if ($opening -eq '{') { '}' } else { ')' }
  $depth = 0
  for ($index = $Start; $index -lt $Code.Length; $index++) {
    if ($Code[$index] -eq $opening) { $depth++ }
    if ($Code[$index] -eq $closing) { $depth-- }
    if ($depth -eq 0) { return $index }
  }
  throw 'Unbalanced Rust public type declaration in SQLite guard'
}

function Get-SqliteTupleFields {
  param([string]$Body)
  $start = 0
  $angle = 0; $paren = 0; $square = 0
  for ($index = 0; $index -lt $Body.Length; $index++) {
    switch ($Body[$index]) {
      '<' { $angle++ }
      '>' { if ($angle -gt 0) { $angle-- } }
      '(' { $paren++ }
      ')' { $paren-- }
      '[' { $square++ }
      ']' { $square-- }
      ',' {
        if ($angle -eq 0 -and $paren -eq 0 -and $square -eq 0) {
          $Body.Substring($start, $index - $start)
          $start = $index + 1
        }
      }
    }
  }
  $Body.Substring($start)
}

function Get-SqliteRustViolations {
  param(
    [Parameter(Mandatory = $true)][AllowEmptyString()][string]$Content,
    [Parameter(Mandatory = $true)][string]$Path,
    [Parameter(Mandatory = $true)]$Package,
    [string[]]$PublicTypes = @(),
    [string]$Root = $repoRoot
  )
  $code = [Stage0.RustGuardLexicalMasker]::Mask($Content)
  $rawNames = @(Get-SqliteRawNames -Code $code)
  $raw = '(?:r#)?(?:' + (($rawNames | ForEach-Object { [regex]::Escape($_) }) -join '|') + ')'
  $drivers = '(?:' + ((@(Get-SqliteDriverNames -Package $Package) | ForEach-Object { [regex]::Escape($_) }) -join '|') + ')'
  $identifier = '(?:r#)?[A-Za-z_][A-Za-z0-9_]*'
  $rawType = '(?:(?:' + $identifier + ')\s*::\s*)*' + $raw + '\b'
  $backdoor = '(?:as_raw|as_raw_connection|raw_connection|with_raw_connection|execute_sql|execute_sql_batch)'
  $rules = @()
  $detections = New-Object 'System.Collections.Generic.List[object]'
  if (-not (Test-SqliteOwner -Package $Package -Root $Root)) {
    $rules += @{ Pattern = '\b' + $drivers + '\b'; Message = 'driver tokens and aliases belong to SQLite owners' }
    $rules += @{ Pattern = '\buse\s+[^;]*\b' + $raw + '\b[^;]*;'; Message = 'raw SQLite handle imports and reexports are prohibited' }
    $rules += @{ Pattern = '\b' + $identifier + '\s*::\s*Connection\b'; Message = 'qualified raw SQLite connections are prohibited' }
    $rules += @{ Pattern = '(?:\b(?:Connection|Transaction)\s*::\s*(?:new_unchecked|open\w*)\b|\bunchecked_transaction\b)'; Message = 'raw SQLite openers and unchecked transactions are prohibited' }
    $rules += @{ Pattern = '(?:(?<!:):(?!:)\s*|&\s*(?:mut\s+)?|->\s*|[<,]\s*|\btype\s+' + $identifier + '\s*=\s*)' + $rawType + '(?!\s*\()'; Message = 'raw SQLite handle types must be replaced by opaque sessions' }
    $rules += @{ Pattern = '\b' + $backdoor + '\b'; Message = 'raw connection and arbitrary SQL helper backdoors are prohibited' }
  } elseif ($storageNames -ccontains [string]$Package.name) {
    # Scoped pub(crate)/pub(super) internals and private fields stay allowed.
    $public = '\bpub\s+(?!\()'
    $rules += @{ Pattern = $public + '(?:use|extern\s+crate)\s+[^;]*\b(?:' + $drivers + '|' + $raw + ')\b[^;]*;'; Message = 'public raw SQLite handle or driver reexports are prohibited' }
    $rules += @{ Pattern = $public + 'type\s+' + $identifier + '(?:\s*<[^;=]*>)?\s*=\s*[^;]*\b' + $raw + '\b'; Message = 'public raw SQLite type aliases are prohibited' }
    $function = '(?:async\s+|unsafe\s+|const\s+|extern\s+)*fn\s+'
    $rules += @{ Pattern = $public + $function + $identifier + '[^;{]*\b' + $raw + '\b'; Message = 'public functions must not expose raw SQLite handles' }
    $rules += @{ Pattern = $public + $identifier + '\s*:\s*[^,;}]*\b' + $raw + '\b'; Message = 'public fields must not expose raw SQLite handles' }
    foreach ($declaration in [regex]::Matches($code, $public + 'struct\s+' + $identifier + '(?:\s*<[^;{}]*>)?\s*\(')) {
      $start = $declaration.Index + $declaration.Length - 1
      $end = Get-SqliteDelimitedEnd -Code $code -Start $start
      foreach ($field in @(Get-SqliteTupleFields -Body $code.Substring($start + 1, $end - $start - 1))) {
        if ($field -match ('^\s*(?:#\s*\[[^\]]*\]\s*)*pub\s+(?!\()[\s\S]*\b' + $raw + '\b')) {
          $detections.Add([PSCustomObject]@{ Index = $declaration.Index; Message = 'public tuple fields must not expose raw SQLite handles' })
          break
        }
      }
    }
    $rules += @{ Pattern = $public + $function + $backdoor + '\b'; Message = 'public raw connection and arbitrary SQL executors are prohibited' }
    foreach ($declaration in [regex]::Matches($code, $public + 'enum\s+' + $identifier + '[^{;]*\{')) {
      $start = $declaration.Index + $declaration.Length - 1
      $end = Get-SqliteDelimitedEnd -Code $code -Start $start
      $body = $code.Substring($start + 1, $end - $start - 1)
      foreach ($variant in [regex]::Matches($body, '\b' + $identifier + '\s*[({]')) {
        $fieldStart = $variant.Index + $variant.Length - 1
        $fieldEnd = Get-SqliteDelimitedEnd -Code $body -Start $fieldStart
        if ($body.Substring($fieldStart + 1, $fieldEnd - $fieldStart - 1) -match ('\b' + $raw + '\b')) {
          $detections.Add([PSCustomObject]@{ Index = $declaration.Index; Message = 'public enum payloads must not expose raw SQLite handles' })
          break
        }
      }
    }
    if ($PublicTypes.Count -gt 0) {
      $types = '(?:' + (($PublicTypes | ForEach-Object { [regex]::Escape($_) }) -join '|') + ')'
      $receiver = '(?:' + $identifier + '\s*::\s*)*' + $types + '\b'
      if ($code -match '\bDeref(?:Mut)?\b') {
        $rules += @{ Pattern = '\bimpl\b[^{};]*\bDeref(?:Mut)?\s+for\s+' + $receiver + '[^{};]*\{[^{}]*\btype\s+Target\s*=\s*' + $rawType; Message = 'public opaque sessions must not Deref to raw SQLite handles' }
      }
      $rules += @{ Pattern = '\bimpl\b[^{};]*\bAs(?:Ref|Mut)\s*<[^{};]*\b' + $raw + '\b[^{};]*>\s+for\s+' + $receiver; Message = 'public opaque sessions must not expose raw SQLite handles through AsRef or AsMut' }
    }
  }
  foreach ($rule in $rules) {
    foreach ($match in [regex]::Matches($code, $rule.Pattern)) {
      $detections.Add([PSCustomObject]@{ Index = $match.Index; Message = $rule.Message })
    }
  }
  $seen = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::Ordinal)
  foreach ($detection in $detections) {
    $line = 1 + [regex]::Matches($code.Substring(0, $detection.Index), "`n").Count
    $diagnostic = "$Path`:$line`: $($detection.Message)"
    if ($seen.Add($diagnostic)) { $diagnostic }
  }
}

function Get-SqliteProductionFiles {
  param([Parameter(Mandatory = $true)][string]$Root, [Parameter(Mandatory = $true)]$Metadata)
  $files = @(Get-RustGuardFiles -RepoRoot $Root -Mode Production -MetadataDocument $Metadata)
  $seen = New-RustGuardFileIdentityDictionary
  foreach ($entry in $files) { $seen.Add($entry.File.FullName, $true); $entry }
  $scannedRoots = New-RustGuardFileIdentityDictionary
  foreach ($unit in @(Get-RustGuardWorkspaceUnits -RepoRoot $Root -MetadataDocument $Metadata)) {
    $scannedRoots.Add($unit.UnitRoot, $true)
  }
  # The common size guard omits vendored EVTX. This boundary has no vendor exemption.
  foreach ($package in @(Get-SqliteWorkspacePackages -Metadata $Metadata)) {
    $unitRoot = [System.IO.Path]::GetDirectoryName([string]$package.manifest_path)
    if ($scannedRoots.ContainsKey($unitRoot)) { continue }
    $unit = [PSCustomObject]@{
      PackageName = [string]$package.name; UnitRoot = $unitRoot
      RelativeRoot = Get-RustGuardRepositoryRelativePath -RepoRoot $Root -FullName $unitRoot
      SourceRoot = Join-Path $unitRoot 'src'
    }
    $candidates = @(Get-RustGuardSourceRustFilesForUnit -Unit $unit)
    foreach ($target in @($package.targets)) {
      if (@($target.kind | Where-Object { $_ -cin @('test', 'bench', 'example') }).Count -gt 0) { continue }
      $candidates += Resolve-RustGuardProductionTargetFile -RepoRoot $Root -Unit $unit -Target $target
    }
    $buildScript = Join-Path $unitRoot 'build.rs'
    if (Test-Path -LiteralPath $buildScript -PathType Leaf) { $candidates += Get-Item -LiteralPath $buildScript }
    foreach ($file in $candidates) {
      if ($seen.ContainsKey($file.FullName)) { continue }
      $seen.Add($file.FullName, $true)
      if (Test-RustGuardPathContainsReparsePoint -RootPath $unitRoot -TargetPath $file.FullName) { throw "SQLite guard source crosses a reparse point: $($file.FullName)" }
      $relative = Get-RustGuardRepositoryRelativePath -RepoRoot $Root -FullName $file.FullName
      Assert-RustGuardProductionSourcePolicy -File $file -RepositoryPath $relative -RepoRoot $Root -UnitRoot $unitRoot -SourceRoot $unit.SourceRoot
      [PSCustomObject]@{ File = $file; Path = $relative; UnitRoot = $unitRoot; SourceRoot = $unit.SourceRoot }
    }
  }
}

function Get-SqliteWorkspaceViolations {
  param([Parameter(Mandatory = $true)][string]$Root, [Parameter(Mandatory = $true)]$Metadata)
  # Validate metadata paths/ownership before using any injected package record.
  [void]@(Get-RustGuardWorkspaceUnits -RepoRoot $Root -MetadataDocument $Metadata)
  [void](Read-RustGuardStrictUtf8Text -Path (Join-Path $Root 'Cargo.toml'))
  $packages = @(Get-SqliteWorkspacePackages -Metadata $Metadata)
  $byRoot = New-RustGuardFileIdentityDictionary
  foreach ($package in $packages) {
    [void](Read-RustGuardStrictUtf8Text -Path ([string]$package.manifest_path))
    Get-SqliteDependencyViolations -Package $package -Root $Root
    $byRoot.Add([System.IO.Path]::GetDirectoryName([string]$package.manifest_path), $package)
  }
  $entries = @(Get-SqliteProductionFiles -Root $Root -Metadata $Metadata)
  $publicTypes = New-RustGuardFileIdentityDictionary
  $contents = New-RustGuardFileIdentityDictionary
  foreach ($entry in $entries) {
    $content = Read-RustGuardStrictUtf8Text -Path $entry.File.FullName
    $contents.Add($entry.File.FullName, $content)
    $mask = [Stage0.RustGuardLexicalMasker]::Mask($content)
    if (-not $publicTypes.ContainsKey($entry.UnitRoot)) { $publicTypes.Add($entry.UnitRoot, @()) }
    foreach ($declaration in [regex]::Matches($mask, '\bpub\s+(?!\()(?:struct|enum)\s+(?<name>(?:r#)?[A-Za-z_][A-Za-z0-9_]*)')) {
      $publicTypes[$entry.UnitRoot] += ($declaration.Groups['name'].Value -replace '^r#', '')
    }
  }
  foreach ($entry in $entries) {
    Get-SqliteRustViolations -Content $contents[$entry.File.FullName] -Path $entry.Path -Package $byRoot[$entry.UnitRoot] -PublicTypes $publicTypes[$entry.UnitRoot] -Root $Root
  }
}

function Invoke-SqliteEncapsulationSelfTest {
  $testRoot = Join-Path $repoRoot ('.codex-tmp/sqlite-encapsulation-guard-' + [guid]::NewGuid().ToString('N'))
  $encoding = New-Object System.Text.UTF8Encoding($false, $true)
  try {
    [void][System.IO.Directory]::CreateDirectory($testRoot)
    [System.IO.File]::WriteAllText((Join-Path $testRoot 'Cargo.toml'), '[workspace]', $encoding)
    $packages = @()
    foreach ($name in @($ownerNames) + @('consumer', 'evtx')) {
      $relative = if ($name -ceq 'evtx') { 'crates/evtx-patched' } elseif ($name -ceq 'consumer') { 'tools/consumer' } else { "crates/$name" }
      $directory = Join-Path $testRoot $relative
      [void][System.IO.Directory]::CreateDirectory((Join-Path $directory 'src'))
      $manifest = Join-Path $directory 'Cargo.toml'
      [System.IO.File]::WriteAllText($manifest, ('[package]' + "`nname = `"$name`"`nversion = `"0.0.0`"`n"), $encoding)
      [System.IO.File]::WriteAllText((Join-Path $directory 'src/lib.rs'), 'pub struct Opaque;', $encoding)
      $dependencies = if ($ownerNames -ccontains $name) { @([PSCustomObject]@{name='rusqlite';rename=$null;kind=$null;target=$null}) } else { @() }
      $packages += [PSCustomObject]@{id=$name;name=$name;manifest_path=$manifest;dependencies=$dependencies;targets=@([PSCustomObject]@{kind=@('lib');src_path=(Join-Path $directory 'src/lib.rs')})}
    }
    $metadata = [PSCustomObject]@{workspace_members=@($packages | ForEach-Object { $_.id });packages=$packages}
    if (@(Get-SqliteWorkspaceViolations -Root $testRoot -Metadata $metadata).Count -ne 0) { throw 'Clean synthetic workspace was rejected' }
    $consumer = $packages | Where-Object { $_.name -ceq 'consumer' }
    $passing = @(
      'fn read(s: &CaseReadSession) -> TransactionOutcome { todo!() }',
      'enum Client { Transaction } fn state() { let value = Client::Transaction; }',
      'enum View { Snapshot(Handle), Transaction(SharedTransaction) }',
      '// rusqlite::Connection; use rusqlite as db; execute_sql("SELECT 1")',
      '/* outer /* use rusqlite::Connection; */ Transaction::new_unchecked(c,b); */ fn safe() {}',
      'let text = "rusqlite::Connection execute_sql as_raw_connection";',
      'let text = r###"use rusqlite::Connection; Transaction::new_unchecked(c,b);"###;',
      'let bytes = br##"rusqlite::Connection"##; let c = b''C''; fn borrowed<''a>(s: &''a CaseReadView) {}',
      'let text = c"rusqlite::Connection"; let raw = cr#"execute_sql"#;'
    )
    $failing = @(
      'fn read(c: &rusqlite::Connection) {}',
      'use rusqlite as sql; fn read(c: &sql::Connection) {}',
      'extern crate rusqlite as sqlite; sqlite::Connection::open(path);',
      'pub use rusqlite::{Connection as Raw, Transaction as Tx};',
      'use persistence_sqlite::connection::Connection as Db; fn read(c: &Db) {}',
      'use parent::{Transaction as Tx}; use Tx as RawTx; fn read(t: &RawTx) {}',
      'fn read(c: &Connection) -> Result<Transaction<''_>, Error> { todo!() }',
      'Transaction::new_unchecked(connection, behavior);',
      'connection.unchecked_transaction();',
      'pub fn execute_sql(session: &CaseWriteSession, sql: &str) {}',
      'fn read(s: &CaseReadSession) { s.as_raw_connection(); }',
      'pub use helper::Connection;',
      'pub type Raw = other::Connection;',
      'fn read() { let factory = other::Connection::open; }',
      'fn read(c: &r#Connection) {}'
    )
    foreach ($code in $passing) {
      if (@(Get-SqliteRustViolations -Content $code -Path 'sample.rs' -Package $consumer -Root $testRoot).Count -ne 0) { throw "False SQLite boundary positive: $code" }
    }
    foreach ($code in $failing) {
      if (@(Get-SqliteRustViolations -Content $code -Path 'sample.rs' -Package $consumer -Root $testRoot).Count -eq 0) { throw "Missed SQLite boundary violation: $code" }
    }
    foreach ($package in @($packages | Where-Object { $ownerNames -ccontains $_.name })) {
      if (@(Get-SqliteRustViolations -Content 'use rusqlite::Connection; pub(crate) fn open(c: &Connection) {}' -Path 'owner.rs' -Package $package -Root $testRoot).Count -ne 0) { throw "Rejected internal SQLite owner: $($package.name)" }
    }
    $storage = $packages | Where-Object { $_.name -ceq 'persistence-sqlite' }
    $ownerExports = @(
      'pub use rusqlite::Connection;',
      'pub type Raw = rusqlite::Connection;',
      'pub fn raw() -> Connection { todo!() }',
      'pub struct Leak { pub connection: Connection }',
      'pub fn execute_sql(sql: &str) {}',
      'impl Deref for Opaque { type Target = Connection; }',
      'use rusqlite::Connection; pub struct Leak(pub Connection);',
      'use rusqlite::Connection; pub struct Leak(u64, pub Option<Connection>);',
      'use rusqlite::Connection; pub enum Leak { Safe { count: u64 }, Raw(Connection) }',
      'use rusqlite::Connection; pub enum Leak { Raw { connection: Connection } }',
      'use rusqlite::Connection; pub struct Leak { raw: Connection } impl Leak { pub const fn leak(&self) -> &Connection { &self.raw } }',
      'use rusqlite::Connection; type Raw = Connection; pub fn leak() -> Raw { todo!() }',
      'type Raw = other::Connection; type Middle = Option<Raw>; pub fn leak() -> Middle { todo!() }',
      'use rusqlite::Connection; pub struct Leak { raw: Connection } impl AsRef<Connection> for Leak { fn as_ref(&self) -> &Connection { &self.raw } }',
      'use rusqlite::Connection; pub struct Leak { raw: Connection } impl AsMut<Connection> for Leak { fn as_mut(&mut self) -> &mut Connection { &mut self.raw } }'
    )
    foreach ($code in $ownerExports) {
      if (@(Get-SqliteRustViolations -Content $code -Path 'owner.rs' -Package $storage -PublicTypes @('Opaque', 'Leak') -Root $testRoot).Count -eq 0) { throw "Missed storage-owner raw export: $code" }
    }
    $ownerInternals = @(
      'pub(crate) struct Internal; impl Deref for Internal { type Target = Connection; }',
      'use rusqlite::Connection; pub struct Opaque(Connection); impl Opaque { pub(crate) const fn raw(&self) -> &Connection { &self.0 } }',
      'use rusqlite::Connection; pub struct Opaque(pub Result<(u64, u64), Error>, Connection);',
      'use rusqlite::Connection; pub struct Opaque { raw: Connection } impl Opaque { fn new(raw: Connection) -> Self { Self { raw } } }',
      'enum Private { Safe { value: u64 }, Raw(Connection) }',
      'pub enum Safe { Snapshot(Handle), Transaction(SharedTransaction) }',
      'pub(crate) struct Private(Connection); impl AsRef<Connection> for Private { fn as_ref(&self) -> &Connection { &self.0 } }'
    )
    foreach ($code in $ownerInternals) {
      if (@(Get-SqliteRustViolations -Content $code -Path 'owner.rs' -Package $storage -PublicTypes @('Opaque') -Root $testRoot).Count -ne 0) { throw "Private storage internals were rejected: $code" }
    }
    foreach ($kind in @($null, 'dev', 'build')) {
      foreach ($target in @($null, 'cfg(windows)')) {
        $consumer.dependencies = @([PSCustomObject]@{name='rusqlite';rename='sqlite-driver';kind=$kind;target=$target})
        if (@(Get-SqliteDependencyViolations -Package $consumer -Root $testRoot).Count -ne 1) { throw 'Missed renamed or target-specific dependency' }
        if (@(Get-SqliteRustViolations -Content 'use sqlite_driver::Connection;' -Path 'alias.rs' -Package $consumer -Root $testRoot).Count -eq 0) { throw 'Missed renamed driver token' }
      }
    }
    $consumer.dependencies = @()
    $spoof = [PSCustomObject]@{name='persistence-sqlite';manifest_path=$consumer.manifest_path;dependencies=$storage.dependencies}
    if (@(Get-SqliteDependencyViolations -Package $spoof -Root $testRoot).Count -ne 1) { throw 'Owner whitelist accepted an unowned package path' }
    $consumerRoot = Split-Path -Parent $consumer.manifest_path
    $extra = Join-Path $consumerRoot 'src/tests'
    [void][System.IO.Directory]::CreateDirectory($extra)
    $sourcePaths = @((Join-Path $extra 'helper.rs'), (Join-Path $consumerRoot 'build.rs'), (Join-Path $consumerRoot 'src/target.txt'), (Join-Path $testRoot 'crates/evtx-patched/src/lib.rs'))
    foreach ($path in $sourcePaths) { [System.IO.File]::WriteAllText($path, 'fn safe() {}', $encoding) }
    $consumer.targets += [PSCustomObject]@{kind=@('bin');src_path=$sourcePaths[2]}
    foreach ($path in $sourcePaths) {
      [System.IO.File]::WriteAllText($path, 'use rusqlite::Connection;', $encoding)
      if (@(Get-SqliteWorkspaceViolations -Root $testRoot -Metadata $metadata).Count -eq 0) { throw "Missed production source discovery: $path" }
      [System.IO.File]::WriteAllText($path, 'fn safe() {}', $encoding)
    }
    [System.IO.File]::WriteAllBytes($sourcePaths[0], [byte[]]@(0xC3, 0x28))
    $invalidUtf8 = $false
    try { [void]@(Get-SqliteWorkspaceViolations -Root $testRoot -Metadata $metadata) } catch { $invalidUtf8 = $_.Exception.Message -match 'not valid UTF-8' }
    if (-not $invalidUtf8) { throw 'Invalid UTF-8 source was accepted' }
    [System.IO.File]::WriteAllText($sourcePaths[0], 'fn safe() {}', $encoding)
    [System.IO.File]::WriteAllBytes($consumer.manifest_path, [byte[]]@(0xC3, 0x28))
    $invalidUtf8 = $false
    try { [void]@(Get-SqliteWorkspaceViolations -Root $testRoot -Metadata $metadata) } catch { $invalidUtf8 = $_.Exception.Message -match 'not valid UTF-8' }
    if (-not $invalidUtf8) { throw 'Invalid UTF-8 manifest was accepted' }
    Write-Host "SQLite encapsulation self-tests passed: $($passing.Count) lexical positives, $($failing.Count) lexical negatives, $($ownerExports.Count) owner export negatives and $($ownerInternals.Count) owner internal positives; dependency kinds, aliases, ownership, exports, discovery and UTF-8. No Cargo process started."
  } finally {
    if (Test-Path -LiteralPath $testRoot) {
      $relative = Get-RustGuardRepositoryRelativePath -RepoRoot $repoRoot -FullName $testRoot
      if (-not $relative.StartsWith('.codex-tmp/sqlite-encapsulation-guard-', [System.StringComparison]::Ordinal)) { throw 'Self-test cleanup escaped its owned directory' }
      Remove-Item -LiteralPath $testRoot -Recurse -Force
    }
  }
}

if ($SelfTest) {
  Invoke-SqliteEncapsulationSelfTest
  return
}

$metadata = Invoke-RustGuardCargoMetadata -RepoRoot $repoRoot
$violations = @(Get-SqliteWorkspaceViolations -Root $repoRoot -Metadata $metadata)
if ($violations.Count -gt 0) {
  throw ("SQLite encapsulation guard failed:`n- " + ($violations -join "`n- "))
}
Write-Host 'SQLite encapsulation guard passed: only persistence-sqlite, persistence-source, artifacts-browser and artifacts-windows own the driver; consumers use opaque sessions.'
