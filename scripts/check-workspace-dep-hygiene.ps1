# Requires -Version 5.1
param([switch]$SelfTest)

Set-StrictMode -Version Latest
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

function Test-UnusedNormalDependency {
  param(
    [string]$DependencyName,
    [string]$MaskedSource
  )

  $ident = $DependencyName.Replace('-', '_')
  return $MaskedSource -notmatch ("\b" + [regex]::Escape($ident) + "\b")
}

function Get-DependencySignature($Dependency) {
  # Cargo already makes normal dependencies available to tests. Keep distinct
  # platform, source, alias and feature selections separate.
  $fields = foreach ($field in 'name','rename','source','path','registry','target','req','optional','uses_default_features') {
    $property = $Dependency.PSObject.Properties[$field]
    if ($null -ne $property) { [string]$property.Value } else { '' }
  }
  return ($fields -join "`0") + "`0" + (@($Dependency.features | Sort-Object -CaseSensitive) -join "`0")
}

function Invoke-SelfTest {
  $maskedCommentOnly = [Stage0.RustGuardLexicalMasker]::Mask('// use fs_exfat::Reader; let s = "fs_exfat";')
  if (-not (Test-UnusedNormalDependency 'fs-exfat' $maskedCommentOnly)) {
    throw 'Workspace dep hygiene self-test failed: commented/string reference hid unused dependency'
  }
  $maskedReal = [Stage0.RustGuardLexicalMasker]::Mask('use fs_ntfs::NtfsReader;')
  if (Test-UnusedNormalDependency 'fs-ntfs' $maskedReal) {
    throw 'Workspace dep hygiene self-test failed: live dependency reference was flagged as unused'
  }
  Write-Host 'Workspace dependency hygiene guard self-test passed'
}

if ($SelfTest) {
  Invoke-SelfTest
  return
}

$metadata = Invoke-RustGuardCargoMetadata -RepoRoot $repoRoot
$memberDirSet = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::OrdinalIgnoreCase)
$workspaceNameSet = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::Ordinal)

foreach ($pkg in @($metadata.packages)) {
  [void]$workspaceNameSet.Add([string]$pkg.name)
  $manifestDir = Split-Path -Parent ([string]$pkg.manifest_path)
  [void]$memberDirSet.Add([System.IO.Path]::GetFullPath($manifestDir))
}

# 1. Reject ghost non-member directories directly under crates/.
$cratesRoot = Join-Path $repoRoot 'crates'
foreach ($dir in Get-ChildItem -LiteralPath $cratesRoot -Directory) {
  $full = [System.IO.Path]::GetFullPath($dir.FullName)
  if (-not $memberDirSet.Contains($full)) {
    $errors.Add("orphan non-workspace crate directory under crates/: crates/$($dir.Name)")
  }
}

# 2. Reject normal workspace [dependencies] that have zero references in the package's src/.
foreach ($pkg in @($metadata.packages)) {
  $pkgRoot = Split-Path -Parent ([string]$pkg.manifest_path)
  $srcRoot = Join-Path $pkgRoot 'src'
  if (-not (Test-Path -LiteralPath $srcRoot -PathType Container)) {
    continue
  }
  $rsFiles = @(Get-ChildItem -LiteralPath $srcRoot -Recurse -File -Filter '*.rs')
  if ($rsFiles.Count -eq 0) {
    continue
  }
  $maskedParts = New-Object System.Collections.Generic.List[string]
  foreach ($file in $rsFiles) {
    $maskedParts.Add([Stage0.RustGuardLexicalMasker]::Mask((Read-StrictUtf8 $file.FullName)))
  }
  $maskedAll = $maskedParts -join "`n"

  $checkedDeps = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::Ordinal)
  $production = New-Object 'System.Collections.Generic.HashSet[string]' ([System.StringComparer]::Ordinal)
  foreach ($dep in @($pkg.dependencies)) {
    if ($null -ne $dep.kind) {
      continue
    }
    [void]$production.Add((Get-DependencySignature $dep))
    $depName = [string]$dep.name
    if (-not $workspaceNameSet.Contains($depName)) {
      continue
    }
    $effectiveName = if (-not [string]::IsNullOrWhiteSpace([string]$dep.rename)) {
      [string]$dep.rename
    } else {
      $depName
    }
    if (-not $checkedDeps.Add($effectiveName)) {
      continue
    }
    if (Test-UnusedNormalDependency $effectiveName $maskedAll) {
      $relManifest = ([string]$pkg.manifest_path).Substring($repoRoot.Length + 1).Replace('\', '/')
      $errors.Add("unused normal workspace dependency in ${relManifest}: $depName (move to [dev-dependencies] or remove)")
    }
  }
  foreach ($dep in @($pkg.dependencies)) {
    if ($dep.kind -eq 'dev' -and $production.Contains((Get-DependencySignature $dep))) {
      $errors.Add("$($pkg.name) repeats the same dependency in [dev-dependencies]: $($dep.name)")
    }
  }
}

if ($errors.Count -gt 0) {
  throw ("Workspace dependency hygiene guard failed:`n- " + ($errors -join "`n- "))
}

Write-Host 'Workspace dependency hygiene guard passed'
