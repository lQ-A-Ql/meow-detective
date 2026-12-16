# Requires -Version 5.1
<#
.SYNOPSIS
  Enforce Stage 3 shallow workspace crate facades.
.DESCRIPTION
  Discovers workspace libraries and renamed dependencies from bounded shared
  cargo metadata. Uses the shared lexical masker, strict UTF-8 reader and
  production source policy; also scans physical tests, benches and examples.
  Module declarations and transitive use/extern-crate aliases classify paths,
  regardless of identifier case. Enum variants and associated items remain legal.
  The seven core crates cap top-level pub mod declarations and expose no reachable
  nested public modules. All root module reexports (including runner and
  instrumentation) undergo the nested-module check without consuming a pub mod slot.
  Cross-crate paths may traverse one module, except domain/transport; same-package
  paths are unrestricted. This source guard does not expand macros or evaluate
  cfg conditions. Compiler contracts remain the authority for Rust visibility.
  Only owned fail_*.rs compiler inputs with a leading E0432/E0433/E0603 error-code
  marker and a verified compiler harness may intentionally reference old paths.
  Other tests and passing compiler inputs are checked. There are no baselines.
  -SelfTest uses owned scratch files and synthetic metadata; it never runs Cargo.
#>
param(
  [switch]$SelfTest,
  [string]$ScratchRoot = (Join-Path $PSScriptRoot '../.codex-tmp')
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
. (Join-Path $PSScriptRoot 'lib/RustGuard.Common.ps1')
. (Join-Path $PSScriptRoot 'lib/CrateFacade.Guard.ps1')
$coreNames = @('persistence-sqlite', 'persistence-source', 'source-kernel', 'app-services', 'evidence-access', 'import-core', 'structure-runtime')

function Get-CrateFacadeAllFiles {
  param([string]$Root, $Metadata, [object[]]$Units)
  $files = New-RustGuardFileIdentityDictionary
  foreach ($entry in @(Get-RustGuardFiles -RepoRoot $Root -Mode Production -MetadataDocument $Metadata)) {
    $files.Add($entry.File.FullName, $entry)
  }
  foreach ($unit in $Units) {
    foreach ($tree in @('tests', 'benches', 'examples')) {
      $directory = Join-Path $unit.UnitRoot $tree
      if (-not (Test-Path -LiteralPath $directory)) { continue }
      $treeUnit = [PSCustomObject]@{ UnitRoot=$unit.UnitRoot; SourceRoot=$directory; RelativeRoot=$unit.RelativeRoot }
      foreach ($file in @(Get-RustGuardSourceRustFilesForUnit -Unit $treeUnit)) {
        if ($files.ContainsKey($file.FullName)) { continue }
        $files.Add($file.FullName, [PSCustomObject]@{
          File=$file; Path=(Get-RustGuardRepositoryRelativePath -RepoRoot $Root -FullName $file.FullName)
          UnitRoot=$unit.UnitRoot; SourceRoot=$unit.SourceRoot
        })
      }
    }
    foreach ($target in @($unit.Package.targets)) {
      if (@($target.kind | Where-Object { $_ -cin @('test', 'bench', 'example') }).Count -eq 0) { continue }
      $path = [string]$target.src_path
      if (-not [System.IO.Path]::IsPathRooted($path) -or -not (Test-Path -LiteralPath $path -PathType Leaf) -or
          (Test-RustGuardPathContainsReparsePoint -RootPath $unit.UnitRoot -TargetPath $path)) {
        throw "Invalid crate-facade test target for $($unit.PackageName): $path"
      }
      $file = Get-Item -LiteralPath $path -Force
      if ($files.ContainsKey($file.FullName)) { continue }
      $files.Add($file.FullName, [PSCustomObject]@{
        File=$file; Path=(Get-RustGuardRepositoryRelativePath -RepoRoot $Root -FullName $file.FullName)
        UnitRoot=$unit.UnitRoot; SourceRoot=$unit.SourceRoot
      })
    }
  }
  return @($files.Values | Sort-Object -Property Path)
}

function Test-CrateFacadeCompilerHarness {
  param([string]$Code, [string]$Mask, [string]$FixtureDirectory)
  # The directory literal must occur in real code, not a comment or another literal.
  $directoryPattern = '\.\s*join\s*\(\s*"' + [regex]::Escape($FixtureDirectory) + '"\s*\)'
  $directoryFound = $false
  foreach ($match in [regex]::Matches($Code, $directoryPattern)) {
    if ($Mask[$match.Index] -eq '.') { $directoryFound = $true }
  }
  if (-not $directoryFound) { return $false }
  foreach ($pattern in @(
    '\bCommand\s*::\s*new\s*\(', '\b(?:var_os\s*\(\s*"RUSTC"|Command\s*::\s*new\s*\(\s*"rustc")', '\bread_dir\s*\(\s*fixtures\s*\)',
    '\bfor\s+source\s+in\s+cases\b', '\.\s*arg\s*\(\s*&\s*source\s*\)',
    '\.\s*output\s*\(', '\.\s*strip_prefix\s*\(\s*"// error-code: "\s*\)',
    '\bassert\s*!\s*\(\s*!\s*result\s*\.\s*status\s*\.\s*success\s*\(',
    '\.\s*all\s*\(\s*\|\s*error\s*\|\s*error\s*\[\s*"code"\s*\]\s*\[\s*"code"\s*\]\s*==\s*expected'
  )) {
    $liveMatch = $false
    foreach ($match in [regex]::Matches($Code, $pattern)) {
      # Every fragment must start at a real lexical token. Literal contents may
      # be tested by the pattern, but comments cannot supply compiler checks.
      if (-not [char]::IsWhiteSpace($Mask[$match.Index])) { $liveMatch = $true }
    }
    if (-not $liveMatch) { return $false }
  }
  # Also verify compiler execution/assertion tokens survived lexical masking.
  return $Mask -match '\bCommand\s*::\s*new' -and $Mask -match '\bassert\s*!\s*\(\s*!\s*result\s*\.\s*status'
}

function Test-CrateFacadeNegativeInput {
  param($Entry, $Unit, [string]$Content, $Contents, [string]$Root)
  if ($Entry.File.Name -cnotmatch '^fail_[A-Za-z0-9_]+\.rs$' -or
      $Content -cnotmatch '\A// error-code: E(?:0432|0433|0603)\r?\n') { return $false }
  if ($coreNames -cnotcontains $Unit.PackageName -or $Unit.RelativeRoot -cne "crates/$($Unit.PackageName)") { return $false }
  $relative = Get-RustGuardRepositoryRelativePath -RepoRoot $Unit.UnitRoot -FullName $Entry.File.FullName
  $directory = ($relative -replace '/[^/]+$', '')
  if ($directory -ceq 'tests/session_contracts' -and $Unit.PackageName -cin @('persistence-sqlite', 'persistence-source')) {
    $harness = Join-Path $Root 'crates/persistence-sqlite/tests/support/session_contract.rs'
    $entryPath = Join-Path $Unit.UnitRoot 'tests/session_contract.rs'
    if (-not $Contents.ContainsKey($harness) -or -not $Contents.ContainsKey($entryPath)) { return $false }
    $code = [string]$Contents[$harness]
    if (-not (Test-CrateFacadeCompilerHarness -Code $code -Mask ([Stage0.RustGuardLexicalMasker]::Mask($code)) -FixtureDirectory $directory)) { return $false }
    $entryCode = [string]$Contents[$entryPath]
    $entryMask = [Stage0.RustGuardLexicalMasker]::Mask($entryCode)
    $bridge = if ($Unit.PackageName -ceq 'persistence-source') { '../../persistence-sqlite/tests/support/session_contract.rs' } else { 'support/session_contract.rs' }
    $bridgePattern = '#\s*\[\s*path\s*=\s*"' + [regex]::Escape($bridge) + '"\s*\]\s*mod\s+contract\s*;'
    return $entryCode -match $bridgePattern -and $entryMask -match '\bcontract\s*::\s*check\s*\(\s*env\s*!\s*\(' -and $entryMask -match '#\s*\[\s*test\s*\]'
  }
  if ($directory -cne 'tests/facade_contracts') { return $false }
  $harness = Join-Path $Unit.UnitRoot 'tests/facade_contract.rs'
  if (-not $Contents.ContainsKey($harness)) { return $false }
  $code = [string]$Contents[$harness]
  $mask = [Stage0.RustGuardLexicalMasker]::Mask($code)
  return $mask -match '#\s*\[\s*test\s*\]' -and (Test-CrateFacadeCompilerHarness -Code $code -Mask $mask -FixtureDirectory $directory)
}

function Get-CrateFacadeWorkspaceViolations {
  param([string]$Root, $Metadata)
  $units = @(Get-RustGuardWorkspaceUnits -RepoRoot $Root -MetadataDocument $Metadata)
  [void](Read-RustGuardStrictUtf8Text -Path (Join-Path $Root 'Cargo.toml'))
  $byRoot = New-RustGuardFileIdentityDictionary
  $libraries = New-RustGuardOrdinalDictionary
  $engine = New-Object Stage3.CrateFacadeGuard
  foreach ($unit in $units) {
    [void](Read-RustGuardStrictUtf8Text -Path ([string]$unit.Package.manifest_path))
    $byRoot.Add($unit.UnitRoot, $unit)
    foreach ($target in @($unit.Package.targets)) {
      if (@($target.kind | Where-Object { $_ -cin @('lib', 'rlib', 'dylib', 'cdylib', 'staticlib', 'proc-macro') }).Count -eq 0) { continue }
      $file = Resolve-RustGuardProductionTargetFile -RepoRoot $Root -Unit $unit -Target $target
      if ($target.PSObject.Properties.Name -cnotcontains 'name' -or [string]::IsNullOrWhiteSpace([string]$target.name)) { throw "Library target name is missing for $($unit.PackageName)" }
      $engine.AddLibrary($unit.PackageId, $unit.PackageName, [string]$target.name, $file.FullName)
      $libraries.Add($unit.PackageId, $unit)
    }
  }
  foreach ($unit in $units) {
    if ($unit.Package.PSObject.Properties.Name -cnotcontains 'dependencies') { throw "Dependency metadata is missing for $($unit.PackageName)" }
    foreach ($dependency in @($unit.Package.dependencies)) {
      $matches = @($libraries.Values | Where-Object { $_.PackageName -ceq [string]$dependency.name })
      if ($dependency.PSObject.Properties.Name -ccontains 'path' -and $null -ne $dependency.path) {
        $dependencyRoot = [System.IO.Path]::GetFullPath([string]$dependency.path)
        $matches = @($matches | Where-Object { $_.UnitRoot.Equals($dependencyRoot, (Get-RustGuardFileSystemStringComparison)) })
      }
      foreach ($target in $matches) {
        $alias = if ($null -ne $dependency.rename) { [string]$dependency.rename } else {
          [string](@($target.Package.targets | Where-Object { @($_.kind | Where-Object { $_ -cin @('lib', 'rlib', 'dylib', 'cdylib', 'staticlib', 'proc-macro') }).Count -gt 0 })[0].name)
        }
        $engine.AddDependency($unit.PackageId, $alias, $target.PackageId)
      }
    }
  }
  $entries = @(Get-CrateFacadeAllFiles -Root $Root -Metadata $Metadata -Units $units)
  $contents = New-RustGuardFileIdentityDictionary
  foreach ($entry in $entries) { $contents.Add($entry.File.FullName, (Read-RustGuardStrictUtf8Text -Path $entry.File.FullName)) }
  foreach ($entry in $entries) {
    $unit = $byRoot[$entry.UnitRoot]
    $content = [string]$contents[$entry.File.FullName]
    $negative = Test-CrateFacadeNegativeInput -Entry $entry -Unit $unit -Content $content -Contents $contents -Root $Root
    $engine.AddSource($unit.PackageId, $entry.File.FullName, $entry.Path, $content, [Stage0.RustGuardLexicalMasker]::Mask($content), $negative)
  }
  foreach ($diagnostic in $engine.Analyze()) { $diagnostic.ToString() }
}

function Invoke-CrateFacadeSelfTest {
  $scratch = [System.IO.Path]::GetFullPath($ScratchRoot)
  $testRoot = Join-Path $scratch ('crate-facade-guard-' + [guid]::NewGuid().ToString('N'))
  $encoding = New-Object System.Text.UTF8Encoding($false, $true)
  $checks = 0
  try {
    [void][System.IO.Directory]::CreateDirectory($testRoot)
    $write = {
      param([string]$Relative, [string]$Text)
      $path = Join-Path $testRoot $Relative
      [void][System.IO.Directory]::CreateDirectory((Split-Path -Parent $path))
      [System.IO.File]::WriteAllText($path, $Text, $encoding)
    }
    & $write 'Cargo.toml' '[workspace]'
    $packages = @()
    foreach ($name in @('persistence-sqlite', 'persistence-source', 'persistence-fjall', 'consumer', 'forensics-desktop', 'app-services', 'domain', 'transport', 'evtx')) {
      $relative = if ($name -ceq 'evtx') { 'crates/evtx-patched' } else { "crates/$name" }
      & $write "$relative/Cargo.toml" "[package]`nname = `"$name`"`nversion = `"0.0.0`"`n"
      & $write "$relative/src/lib.rs" 'pub struct RootItem;'
      $targetName = if ($name -ceq 'forensics-desktop') { 'forensics_desktop_lib' } else { $name.Replace('-', '_') }
      $packages += [PSCustomObject]@{
        id=$name; name=$name; manifest_path=(Join-Path $testRoot "$relative/Cargo.toml"); dependencies=@()
        targets=@([PSCustomObject]@{name=$targetName; kind=@('lib'); src_path=(Join-Path $testRoot "$relative/src/lib.rs")})
      }
    }
    $metadata = [PSCustomObject]@{workspace_members=@($packages | ForEach-Object { $_.id }); packages=$packages}
    $consumer = $packages | Where-Object { $_.name -ceq 'consumer' }
    $consumer.dependencies = @(
      [PSCustomObject]@{name='persistence-sqlite';rename='renamed-db';kind=$null;target=$null;path=(Join-Path $testRoot 'crates/persistence-sqlite')},
      [PSCustomObject]@{name='persistence-sqlite';rename=$null;kind='dev';target=$null;path=(Join-Path $testRoot 'crates/persistence-sqlite')}
    )
    foreach ($name in @('forensics-desktop', 'app-services', 'domain', 'transport')) {
      $consumer.dependencies += [PSCustomObject]@{name=$name;rename=$null;kind=$null;target=$null;path=(Join-Path $testRoot "crates/$name")}
    }
    ($packages | Where-Object { $_.name -ceq 'persistence-source' }).dependencies = @(
      [PSCustomObject]@{name='persistence-fjall';rename=$null;kind=$null;target=$null;path=(Join-Path $testRoot 'crates/persistence-fjall')},
      [PSCustomObject]@{name='persistence-sqlite';rename=$null;kind='dev';target=$null;path=(Join-Path $testRoot 'crates/persistence-sqlite')}
    )
    & $write 'crates/persistence-sqlite/src/lib.rs' @'
mod private;
pub mod api;
pub use private::runner;
mod fixture;
pub mod fixture_facade { pub use crate::fixture::files; }
'@
    & $write 'crates/persistence-sqlite/src/fixture.rs' 'mod files; pub use files::files;'
    & $write 'crates/persistence-sqlite/src/fixture/files.rs' 'pub fn files() {}'
    & $write 'crates/persistence-sqlite/src/api.rs' @'
mod hidden;
pub use hidden::{Choice, lower, Thing, build};
mod same;
pub use same::same;
mod Inner;
pub(crate) mod UpperInternal;
'@
    & $write 'crates/persistence-sqlite/src/api/hidden.rs' 'pub enum Choice { Value } pub struct lower; impl lower { pub fn value() {} } pub struct Thing; pub fn build() {}'
    & $write 'crates/persistence-sqlite/src/api/same.rs' 'pub fn same() {}'
    & $write 'crates/persistence-sqlite/src/api/Inner.rs' 'pub struct Item;'
    & $write 'crates/persistence-sqlite/src/api/UpperInternal.rs' 'pub struct Item;'
    & $write 'crates/persistence-sqlite/src/private.rs' 'pub mod runner;'
    & $write 'crates/persistence-sqlite/src/private/runner.rs' 'pub fn run() {}'
    & $write 'crates/persistence-fjall/src/lib.rs' 'pub mod instrumentation { pub struct Stats; }'
    & $write 'crates/persistence-source/src/lib.rs' 'pub use persistence_fjall::instrumentation;'
    & $write 'crates/domain/src/lib.rs' 'pub mod outer { pub mod inner { pub struct Value; } }'
    & $write 'crates/transport/src/lib.rs' 'pub mod outer { pub mod inner { pub struct Value; } }'
    & $write 'crates/app-services/src/lib.rs' 'pub mod local { mod nested { pub struct Value; } pub use nested::Value; }'
    & $write 'crates/forensics-desktop/src/lib.rs' 'pub mod api { mod inner { pub struct Value; } pub use inner::Value; }'
    $assert = {
      param([string]$Code, [bool]$Fails, [string]$Label)
      & $write 'crates/consumer/src/lib.rs' $Code
      $found = @(Get-CrateFacadeWorkspaceViolations -Root $testRoot -Metadata $metadata)
      if (($found.Count -gt 0) -ne $Fails) { throw "Crate-facade self-test failed ($Label): expected fails=$Fails; diagnostics=$($found -join '; '); code=$Code" }
      $script:crateFacadeSelfTestChecks++
    }
    $script:crateFacadeSelfTestChecks = 0
    foreach ($code in @(
      'use persistence_sqlite::api::{Thing, Choice}; fn value() { let _ = Choice::Value; }',
      'use persistence_sqlite::api::{same}; fn x() { persistence_sqlite::api::same(); same(); }',
      'fn x() { persistence_sqlite::fixture_facade::files(); }',
      'use persistence_sqlite::api::Choice::Value; fn value() { let _ = persistence_sqlite::api::Choice::Value; }',
      'fn value() { persistence_sqlite::api::lower::value(); persistence_sqlite::runner::run(); }',
      'use persistence_sqlite::api as api; use api::{Thing, lower as value}; fn x() { value::value(); }',
      'use persistence_sqlite as db; use db::api::Choice; use Choice::Value;',
      'use :: persistence_sqlite :: api :: {self as api, lower}; fn x() { api::lower::value(); }',
      'fn value() { :: persistence_sqlite :: api :: Choice :: Value; }',
      'mod helper { use persistence_sqlite::api as first; pub use first as second; } helper::second::lower::value();',
      'mod outer { mod inner { pub use persistence_sqlite::api::Thing; } fn x() { crate::outer::inner::Thing; } }',
      'mod outer { mod inner { pub use persistence_sqlite::api as facade; } fn x() { crate::outer::inner::facade::Thing; } }',
      'mod app_services { pub mod local { pub fn run() {} } } app_services::local::run();',
      'mod app_services { pub mod local { pub mod nested { pub fn run() {} } } } app_services::local::nested::run();',
       'struct persistence_sqlite; fn x() { persistence_sqlite::api::hidden::Thing; }',
       'mod child { struct persistence_sqlite; fn x() { persistence_sqlite::api::hidden::Thing; } }',
       'use persistence_sqlite::api as api; mod child { use super::api; fn x() { api::lower::value(); } }',
       'fn outer() { mod persistence_sqlite { pub mod api { pub mod hidden { pub struct Thing; } } } let _ = persistence_sqlite::api::hidden::Thing; }',
       'fn outer() { struct persistence_sqlite; let _ = persistence_sqlite::api::hidden::Thing; }',
      'use persistence_sqlite::api::*; Choice::Value; lower::value();',
      'use persistence_sqlite::api::*; use std::io; fn x() { io::Read; }',
      'use persistence_sqlite::api::*; use std::io::{self, Read}; fn x() { io::Read; }',
      'use persistence_sqlite::api::*; use std::{same::Thing, io::Read};',
      'use renamed_db::api::Thing; use forensics_desktop_lib::api::Value;',
      'fn value() { domain::outer::inner::Value; transport::outer::inner::Value; }',
      '// use persistence_sqlite::api::hidden::Thing;' + "`n" + 'const S: &str = "persistence_sqlite::api::hidden::Thing";',
      '/* outer /* use persistence_sqlite::api::hidden::Thing; */ nested */ fn x() {}',
      'const S: &str = r###"use persistence_sqlite::api::hidden::Thing;"###; const B: &[u8] = br#"hidden"#;',
      'fn x<''a>(s: &''a str) { let c = ''x''; let b = b''x''; let c = c"persistence_sqlite::api::hidden::Thing"; }'
    )) { & $assert $code $false 'allowed shallow/item/literal path' }
    foreach ($code in @(
      'fn x() { persistence_sqlite::api::same::same(); }',
      'use persistence_sqlite::api::hidden::Thing;',
      'use persistence_sqlite::{api::{hidden::{Thing, Choice}, lower}};',
      'use persistence_sqlite::{api::{hidden::{Thing}}};',
      'use persistence_sqlite :: api :: UpperInternal :: Item;',
      'fn value() { persistence_sqlite::api::Inner::Item; }',
      'use persistence_sqlite::api as api; use api::hidden::Thing;',
      'use persistence_sqlite::api::*; use persistence_sqlite::api::hidden as io; fn x() { io::Thing; }',
      'use persistence_sqlite as db; use db::api as middle; use middle as last; last::hidden::Thing;',
      'extern crate persistence_sqlite as db; db::api::hidden::Thing;',
      'fn value() { :: persistence_sqlite :: api :: Inner :: Item; }',
      'fn value() { return :: persistence_sqlite :: api :: Inner :: Item; }',
      'mod alias { pub use persistence_sqlite::api as api; } alias::api::hidden::Thing;',
      'mod helper { use persistence_sqlite::api as first; pub use first as second; } helper::second::hidden::Thing;',
      'mod outer { mod inner { pub use persistence_sqlite::api as facade; } fn x() { crate::outer::inner::facade::hidden::Thing; } }',
      'use persistence_sqlite::api::*; hidden::Thing;',
      'use persistence_sqlite::api::*; use hidden as later; later::Thing;',
      'use renamed_db::{api::{hidden as detail}}; detail::Thing;',
      'fn x() { app_services::local::nested::Value; }',
      'fn x() { forensics_desktop_lib::api::inner::Value; }',
      'mod a { use persistence_sqlite::api as api; fn x() { api::hidden::Thing; } }',
       'struct persistence_sqlite; mod child { fn x() { persistence_sqlite::api::hidden::Thing; } }',
       'mod outer { struct persistence_sqlite; mod child { fn x() { persistence_sqlite::api::hidden::Thing; } } }',
       'use persistence_sqlite::api as api; mod child { use super::*; fn x() { api::hidden::Thing; } }',
       'fn outer() { mod helper { pub use persistence_sqlite::api as alias; } let _ = helper::alias::hidden::Thing; }',
      'use persistence_sqlite::api::*; use persistence_sqlite::api::hidden as a; a::Thing;'
    )) { & $assert $code $true 'forbidden cross-crate module traversal' }
    & $assert '' $false 'clean workspace'
    foreach ($surface in @(
      'pub mod api { pub mod nested { pub struct Value; } }',
      'mod private { pub mod nested {} } pub use private as api;',
      'mod private { pub mod nested {} } use private as middle; pub use middle as api;',
      'pub mod api { mod hidden {} pub use self::hidden as Upper; }',
      'mod hidden { pub mod lower {} } pub mod api { pub use crate::hidden::lower; }',
      'mod first { pub mod deep {} } mod second { pub use crate::first::*; } pub use second as api;',
      'mod first { pub mod api { pub mod deep {} } } pub use first::*;',
      'mod private { mod hidden {} } pub mod api { pub use crate::private::hidden; }',
      'mod private { pub mod api {} } pub use private::*; pub mod b {} pub mod c {} pub mod d {} pub mod e {}',
      'pub mod a {} pub mod b {} pub mod c {} pub mod d {}'
    )) {
      & $write 'crates/persistence-sqlite/src/lib.rs' $surface
      & $assert '' $true 'public module caps/nested aliases'
    }
    & $write 'crates/persistence-sqlite/src/lib.rs' 'pub mod api; mod private; pub use private::runner;'
    foreach ($surface in @(
      'mod hidden; pub use hidden::{Choice, lower, Thing, build}; mod lower_module {} use lower_module as first; pub use first as Upper;',
      'mod hidden; pub use hidden::{Choice, lower, Thing, build}; mod Upper {} pub use Upper as lower_module;'
    )) {
      & $write 'crates/persistence-sqlite/src/api.rs' $surface
      & $assert '' $true 'file-backed facade module alias leak'
    }
    & $write 'crates/persistence-sqlite/src/api.rs' 'mod hidden; pub use hidden::{Choice, lower, Thing, build}; mod Inner; pub(crate) mod UpperInternal;'
    foreach ($relative in @('src/tests/helper.rs', 'build.rs', 'src/custom.input', 'tests/regular.rs', 'benches/regular.rs', 'examples/regular.rs', 'tests/fail_unowned.rs')) {
      $path = "crates/consumer/$relative"
      & $write $path 'use persistence_sqlite::api::hidden::Thing;'
      if ($relative -ceq 'src/custom.input') { $consumer.targets += [PSCustomObject]@{name='custom';kind=@('bin');src_path=(Join-Path $testRoot $path)} }
      & $assert '' $true "source discovery $relative"
      & $write $path 'fn safe() {}'
    }
    & $write 'crates/consumer/tests/chained.rs' 'mod support; use support::alias as api; api::hidden::Thing;'
    & $write 'crates/consumer/tests/support.rs' 'pub use persistence_sqlite::api as alias;'
    & $assert '' $true 'file-backed test helper alias'
    & $write 'crates/consumer/tests/chained.rs' 'mod support; use support::alias as api; api::lower::value();'
    & $assert '' $false 'file-backed test item path'
     & $write 'crates/consumer/tests/shared_a.rs' 'mod alias { pub mod api { pub mod hidden { pub struct Thing; } } } #[path="support/shared_context.rs"] mod shared;'
     & $write 'crates/consumer/tests/shared_b.rs' 'use persistence_sqlite as alias; #[path="support/shared_context.rs"] mod shared;'
     & $write 'crates/consumer/tests/support/shared_context.rs' 'pub fn check() { let _ = super::alias::api::hidden::Thing; }'
     & $assert '' $true 'shared path helper resolves every parent context'
     & $write 'crates/consumer/tests/support/shared_context.rs' 'pub fn check() { let _ = super::alias::api::Thing; }'
     & $assert '' $false 'shared path helper preserves legal shallow contexts'
     & $write 'crates/consumer/tests/shared_a.rs' 'use persistence_sqlite as alias; #[path="support/shared_context.rs"] mod shared;'
     & $write 'crates/consumer/tests/shared_b.rs' 'mod alias { pub mod api { pub mod hidden { pub struct Thing; } } } #[path="support/shared_context.rs"] mod shared;'
     & $write 'crates/consumer/tests/support/shared_context.rs' 'pub fn check() { let _ = super::alias::api::hidden::Thing; }'
     & $assert '' $true 'shared path helper is independent of parent enumeration order'
     & $write 'crates/consumer/tests/shared_a.rs' 'pub struct Safe;'
     & $write 'crates/consumer/tests/shared_b.rs' 'pub struct Safe;'
     & $write 'crates/consumer/tests/support/shared_context.rs' 'pub fn check() {}'
     & $write 'crates/consumer/tests/foreign_context.rs' '#[path="../../app-services/tests/shared.rs"] mod shared;'
     & $write 'crates/app-services/tests/shared.rs' 'pub fn check() { let _ = persistence_sqlite::api::hidden::Thing; }'
     & $assert '' $true 'cross-package helper resolves importing target dependencies'
     & $write 'crates/app-services/tests/shared.rs' 'pub fn check() { let _ = persistence_sqlite::api::Thing; }'
     & $assert '' $false 'cross-package helper preserves importing target shallow paths'
     & $write 'crates/consumer/tests/foreign_context.rs' 'pub struct Safe;'
     & $write 'crates/app-services/tests/shared.rs' 'pub fn check() {}'
    & $write 'crates/persistence-sqlite/src/local.rs' 'use crate::api::hidden::Thing; use persistence_sqlite::api::hidden::Thing;'
    & $assert '' $false 'same crate paths'
    & $write 'crates/persistence-source/src/lib.rs' 'pub mod a {} pub mod b {} pub mod c {} pub mod d {} pub mod e {} pub mod f {} pub mod g {} pub mod h {} pub mod i {} pub use persistence_fjall::instrumentation;'
    & $assert '' $false 'nine modules plus instrumentation'
    & $write 'crates/persistence-fjall/src/lib.rs' 'pub mod instrumentation { pub mod leaked {} }'
    & $assert '' $true 'nested instrumentation module leak'
    & $write 'crates/persistence-fjall/src/lib.rs' 'pub mod instrumentation { pub struct Stats; }'
    & $write 'crates/persistence-source/src/lib.rs' 'pub use persistence_fjall::instrumentation;'
    # A fail_ name or marker alone cannot hide an ordinary integration test.
    & $write 'crates/persistence-sqlite/tests/facade_contracts/fail_old.rs' "// error-code: E0603`nuse persistence_source::instrumentation::private::Hidden;"
    & $assert '' $false 'unknown module remains compiler-owned'
    & $write 'crates/persistence-sqlite/tests/facade_contracts/fail_old.rs' "// error-code: E0603`nuse persistence_sqlite::api::hidden::Thing;"
    # This belongs to persistence-sqlite; exercise an external input owner instead.
    & $write 'crates/persistence-source/tests/facade_contracts/fail_old.rs' "// error-code: E0603`nuse persistence_sqlite::api::hidden::Thing;"
    & $assert '' $true 'unverified negative input remains scanned'
    & $write 'crates/persistence-source/tests/facade_contract.rs' @'
#[test]
fn contract() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/facade_contracts");
    let cases = std::fs::read_dir(fixtures).unwrap();
    for source in cases {
        let text = std::fs::read_to_string(&source).unwrap();
        let result = Command::new("rustc").arg(&source).output().unwrap();
        let expected = text.lines().next().unwrap().strip_prefix("// error-code: ").unwrap();
        assert!(!result.status.success());
        assert!(errors.iter().all(|error| error["code"]["code"] == expected));
    }
}
'@
    & $assert '' $false 'verified owned compiler-negative source'
     & $write 'crates/consumer/tests/imported_negative.rs' '#[path="../../persistence-source/tests/facade_contracts/fail_old.rs"] mod imported;'
     & $assert '' $true 'compiler-negative exemption does not transfer across package imports'
     & $write 'crates/consumer/tests/imported_negative.rs' 'pub struct Safe;'
     & $write 'crates/persistence-source/tests/imported_negative.rs' '#[path="facade_contracts/fail_old.rs"] mod imported;'
     & $assert '' $true 'compiler-negative exemption does not transfer to a linked module'
     & $write 'crates/persistence-source/tests/imported_negative.rs' 'pub struct Safe;'

    & $write 'crates/persistence-source/tests/facade_contract.rs' @'
#[test]
fn contract() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/facade_contracts");
    let cases = std::fs::read_dir(fixtures).unwrap();
    for source in cases {
        let result = Command::new("rustc").arg(&source).output().unwrap();
        // .strip_prefix("// error-code: ")
        // assert!(!result.status.success());
        // .all(|error| error["code"]["code"] == expected)
    }
}
'@
    & $assert '' $true 'comment-only compiler assertions cannot exempt fixtures'
    & $write 'crates/persistence-source/tests/facade_contract.rs' @'
#[test]
fn contract() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/facade_contracts");
    let cases = std::fs::read_dir(fixtures).unwrap();
    for source in cases {
        let text = std::fs::read_to_string(&source).unwrap();
        let result = Command::new("rustc").arg(&source).output().unwrap();
        let expected = text.lines().next().unwrap().strip_prefix("// error-code: ").unwrap();
        assert!(!result.status.success());
        assert!(errors.iter().all(|error| error["code"]["code"] == expected));
    }
}
'@
    & $write 'crates/persistence-source/tests/facade_contracts/pass_old.rs' 'use persistence_sqlite::api::hidden::Thing;'
    & $assert '' $true 'passing compiler input stays covered'
    & $write 'crates/persistence-source/tests/facade_contracts/pass_old.rs' 'pub struct Fine;'
    & $write 'crates/persistence-source/tests/facade_contracts/fail_old.rs' "// error-code: E0599`nuse persistence_sqlite::api::hidden::Thing;"
    & $assert '' $true 'unrelated negative error-code stays covered'
    & $write 'crates/persistence-source/tests/facade_contracts/fail_old.rs' 'pub struct Fine;'
    [System.IO.File]::WriteAllBytes((Join-Path $testRoot 'crates/consumer/src/lib.rs'), [byte[]]@(0xC3, 0x28))
    $rejected = $false
    try { [void]@(Get-CrateFacadeWorkspaceViolations -Root $testRoot -Metadata $metadata) } catch { $rejected = $_.Exception.Message -match 'not valid UTF-8' }
    if (-not $rejected) { throw 'Invalid UTF-8 source was accepted' }
    & $write 'crates/consumer/src/lib.rs' ''
    [System.IO.File]::WriteAllBytes($consumer.manifest_path, [byte[]]@(0xC3, 0x28))
    $rejected = $false
    try { [void]@(Get-CrateFacadeWorkspaceViolations -Root $testRoot -Metadata $metadata) } catch { $rejected = $_.Exception.Message -match 'not valid UTF-8' }
    if (-not $rejected) { throw 'Invalid UTF-8 manifest was accepted' }
    Write-Host "Crate-facade self-tests passed: $($script:crateFacadeSelfTestChecks) workspace cases plus strict UTF-8 source/manifest rejection; no Cargo process started."
  } finally {
    if (Test-Path -LiteralPath $testRoot) {
      $owned = Get-RustGuardRepositoryRelativePath -RepoRoot $scratch -FullName $testRoot
      if ($owned -cnotmatch '^crate-facade-guard-[a-f0-9]{32}$') { throw 'Crate facade self-test cleanup escaped its owned scratch directory' }
      Remove-Item -LiteralPath $testRoot -Recurse -Force
    }
  }
}

# Dot-sourcing loads the guard functions without starting Cargo or a scan.
if ($MyInvocation.InvocationName -eq '.') { return }
if ($SelfTest) { Invoke-CrateFacadeSelfTest; return }
$metadata = Invoke-RustGuardCargoMetadata -RepoRoot $repoRoot
$violations = @(Get-CrateFacadeWorkspaceViolations -Root $repoRoot -Metadata $metadata)
if ($violations.Count -gt 0) { throw ("Crate-facade guard failed:`n- " + ($violations -join "`n- ")) }
Write-Host 'Crate-facade guard passed: bounded core facade modules, no nested public core modules, and shallow cross-crate workspace paths.'
