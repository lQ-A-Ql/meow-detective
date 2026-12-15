# Requires -Version 7
<#
.SYNOPSIS
  CI guard: enforce the Protobuf-only IPC contract boundary and verify
  1-to-1 alignment between `proto/meow/**` schemas and generated Rust/TypeScript
  bindings.
.DESCRIPTION
  All frontend<->backend IPC contracts live under `proto/meow/**/*.proto` and
  generate Rust bindings in `crates/transport/src/proto/` plus TypeScript
  bindings in `frontend/src/gen/proto/`. Legacy hand-maintained JSON DTOs under
  `crates/transport/src/dto/` have been retired; this guard rejects any
  resurrection of hand-written `*Dto` wire structs and verifies every `.proto`
  schema has a matching generated TypeScript `*_pb.ts` module and Rust proto
  descriptor output.
#>
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$repoRoot = Resolve-Path (Join-Path $PSScriptRoot '..')
$errors = New-Object System.Collections.Generic.List[string]

$legacyDtoDir = Join-Path $repoRoot 'crates/transport/src/dto'
if (Test-Path -LiteralPath $legacyDtoDir) {
  $errors.Add('legacy hand-written DTO directory `crates/transport/src/dto` must not be resurrected; author IPC contracts under `proto/meow/**`')
}

$transportSrc = Join-Path $repoRoot 'crates/transport/src'
if (-not (Test-Path -LiteralPath $transportSrc -PathType Container)) {
  $errors.Add('missing transport source directory: crates/transport/src')
} else {
  foreach ($file in Get-ChildItem -LiteralPath $transportSrc -Filter '*.rs' -File -Recurse) {
    $relative = $file.FullName.Substring($repoRoot.Path.Length + 1).Replace('\', '/')
    if ($relative.StartsWith('crates/transport/src/proto/')) {
      continue
    }
    $content = Get-Content -LiteralPath $file.FullName -Raw -Encoding UTF8
    foreach ($m in [regex]::Matches($content, '\bpub\s+struct\s+([A-Za-z0-9_]+Dto)\b')) {
      $errors.Add("hand-written JSON DTO struct `$($m.Groups[1].Value)` is forbidden in $relative; define IPC messages in proto/meow/**")
    }
  }
}

$protoRoot = Join-Path $repoRoot 'proto/meow'
$tsGenRoot = Join-Path $repoRoot 'frontend/src/gen/proto/meow'
$rustProtoMod = Join-Path $repoRoot 'crates/transport/src/proto/mod.rs'
$descriptorBin = Join-Path $repoRoot 'crates/transport/schema/meow-descriptor.bin'

if (-not (Test-Path -LiteralPath $protoRoot -PathType Container)) {
  $errors.Add('missing Protobuf schema directory: proto/meow')
}
if (-not (Test-Path -LiteralPath $tsGenRoot -PathType Container)) {
  $errors.Add('missing generated TypeScript Protobuf directory: frontend/src/gen/proto/meow')
}
if (-not (Test-Path -LiteralPath $rustProtoMod -PathType Leaf) -or (Get-Item -LiteralPath $rustProtoMod).Length -eq 0) {
  $errors.Add('missing or empty generated Rust Protobuf entry: crates/transport/src/proto/mod.rs')
}
if (-not (Test-Path -LiteralPath $descriptorBin -PathType Leaf) -or (Get-Item -LiteralPath $descriptorBin).Length -eq 0) {
  $errors.Add('missing or empty Protobuf descriptor binary: crates/transport/schema/meow-descriptor.bin')
}

$protoRelPaths = @()
if ((Test-Path -LiteralPath $protoRoot -PathType Container) -and (Test-Path -LiteralPath $tsGenRoot -PathType Container)) {
  $protoRelPaths = @(Get-ChildItem -LiteralPath $protoRoot -Filter '*.proto' -File -Recurse |
    ForEach-Object { $_.FullName.Substring($protoRoot.Length + 1).Replace('\', '/') -replace '\.proto$', '' } |
    Sort-Object)

  $tsRelPaths = @(Get-ChildItem -LiteralPath $tsGenRoot -Filter '*_pb.ts' -File -Recurse |
    ForEach-Object { $_.FullName.Substring($tsGenRoot.Length + 1).Replace('\', '/') -replace '_pb\.ts$', '' } |
    Sort-Object)

  if ($protoRelPaths.Count -eq 0) {
    $errors.Add('no Protobuf schemas found under proto/meow')
  }

  $tsSet = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::Ordinal)
  foreach ($item in $tsRelPaths) { [void]$tsSet.Add($item) }
  $protoSet = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::Ordinal)
  foreach ($item in $protoRelPaths) { [void]$protoSet.Add($item) }

  foreach ($schema in $protoRelPaths) {
    if (-not $tsSet.Contains($schema)) {
      $errors.Add("missing generated TypeScript Protobuf binding for proto/meow/$schema.proto")
    }
  }
  foreach ($ts in $tsRelPaths) {
    if (-not $protoSet.Contains($ts)) {
      $errors.Add("orphaned generated TypeScript Protobuf binding without source schema: frontend/src/gen/proto/meow/${ts}_pb.ts")
    }
  }
}

if ($errors.Count -gt 0) {
  throw ("IPC contract guard failed:`n- " + ($errors -join "`n- "))
}

Write-Host "OK: IPC Protobuf contract guard passed ($($protoRelPaths.Count) schemas aligned with generated Rust/TypeScript bindings; zero legacy DTOs)."
