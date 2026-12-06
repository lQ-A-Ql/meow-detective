# Requires -Version 5.1
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$rustProtoRoot = Join-Path $repoRoot 'crates/transport/src/proto'
$frontendProtoRoot = Join-Path $repoRoot 'frontend/src/gen/proto'

foreach ($path in @($rustProtoRoot, $frontendProtoRoot)) {
  if (-not (Test-Path -LiteralPath $path -PathType Container)) {
    throw "Generated proto output is missing: $path"
  }
}

$snapshotRoot = Join-Path $repoRoot '.codex-tmp/proto-verify'
if (Test-Path -LiteralPath $snapshotRoot) {
  Remove-Item -LiteralPath $snapshotRoot -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $snapshotRoot | Out-Null

Copy-Item -LiteralPath $rustProtoRoot -Destination (Join-Path $snapshotRoot 'rust') -Recurse
Copy-Item -LiteralPath $frontendProtoRoot -Destination (Join-Path $snapshotRoot 'ts') -Recurse

Push-Location $repoRoot
try {
  & powershell -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'generate-proto.ps1')
  if ($LASTEXITCODE -ne 0) {
    throw 'Proto regeneration failed'
  }
} finally {
  Pop-Location
}

function Get-RelativeFileHashes {
  param([Parameter(Mandatory = $true)][string]$Root)

  $hashes = @{}
  foreach ($file in Get-ChildItem -LiteralPath $Root -Recurse -File) {
    $relative = $file.FullName.Substring($Root.Length + 1).Replace('\', '/')
    $hashes[$relative] = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash
  }
  return $hashes
}

$failures = @()
foreach ($pair in @(
    @{ Name = 'rust'; Root = $rustProtoRoot; Snapshot = (Join-Path $snapshotRoot 'rust') },
    @{ Name = 'ts'; Root = $frontendProtoRoot; Snapshot = (Join-Path $snapshotRoot 'ts') }
  )) {
  $current = Get-RelativeFileHashes -Root $pair.Root
  $expected = Get-RelativeFileHashes -Root $pair.Snapshot
  foreach ($key in $expected.Keys) {
    if (-not $current.ContainsKey($key)) {
      $failures += "$($pair.Name): generated file is missing: $key"
    } elseif ($current[$key] -ne $expected[$key]) {
      $failures += "$($pair.Name): generated file is stale: $key"
    }
  }
  foreach ($key in $current.Keys) {
    if (-not $expected.ContainsKey($key)) {
      $failures += "$($pair.Name): generated file has no proto source: $key"
    }
  }
}

if ($failures.Count -gt 0) {
  Write-Error ("Proto generated output does not match its schema:`n" + ($failures -join "`n"))
}

Write-Host 'Proto generated output matches its schema'
