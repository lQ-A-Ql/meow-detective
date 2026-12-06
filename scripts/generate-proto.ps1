# Requires -Version 5.1
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$stagingRoot = Join-Path $repoRoot '.codex-tmp/proto-gen/rust'
$rustOut = Join-Path $repoRoot 'crates/transport/src/proto'

if (Test-Path -LiteralPath $stagingRoot) {
  Remove-Item -LiteralPath $stagingRoot -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $stagingRoot | Out-Null

Push-Location $repoRoot
try {
  & buf generate
  if ($LASTEXITCODE -ne 0) {
    throw 'buf generate failed'
  }
} finally {
  Pop-Location
}

function Move-GeneratedRustModule {
  param([Parameter(Mandatory = $true)][string]$Package)

  $source = Join-Path $stagingRoot "$Package.rs"
  if (-not (Test-Path -LiteralPath $source -PathType Leaf)) {
    throw "Generated Rust module is missing: $Package.rs"
  }
  $relative = ($Package -replace '\.', '/') + '.rs'
  $destination = Join-Path $rustOut $relative
  New-Item -ItemType Directory -Force -Path (Split-Path -Parent $destination) | Out-Null
  Move-Item -LiteralPath $source -Destination $destination -Force
}

Move-GeneratedRustModule -Package 'meow.common.v1'
Move-GeneratedRustModule -Package 'meow.evidence.v1'

Push-Location $repoRoot
try {
  & cargo fmt -p transport
  if ($LASTEXITCODE -ne 0) {
    throw 'Formatting generated Rust modules failed'
  }
  & pnpm --dir frontend exec prettier --write src/gen/proto
  if ($LASTEXITCODE -ne 0) {
    throw 'Formatting generated TypeScript modules failed'
  }
} finally {
  Pop-Location
}

Write-Host 'Proto generation completed'
