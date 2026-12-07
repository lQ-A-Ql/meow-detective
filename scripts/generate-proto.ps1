# Requires -Version 5.1
param([switch]$Check)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$stageParent = Join-Path $repoRoot '.codex-tmp/proto-gen'
$stageRoot = Join-Path $stageParent ([guid]::NewGuid().ToString('N'))
$rustOut = Join-Path $repoRoot 'crates/transport/src/proto'
$typescriptOut = Join-Path $repoRoot 'frontend/src/gen/proto'
$schemaOut = Join-Path $repoRoot 'crates/transport/schema'
$versions = Get-Content -LiteralPath (Join-Path $repoRoot 'proto/toolchain.json') -Raw | ConvertFrom-Json

function Assert-OwnedPath([string]$Path, [string]$Root) {
  $absoluteRoot = [System.IO.Path]::GetFullPath($Root).TrimEnd('\', '/')
  $absolutePath = [System.IO.Path]::GetFullPath($Path)
  $prefix = $absoluteRoot + [System.IO.Path]::DirectorySeparatorChar
  if (-not $absolutePath.StartsWith($prefix, [System.StringComparison]::OrdinalIgnoreCase)) {
    throw "Path leaves its owned directory: $absolutePath"
  }
  $current = $absolutePath
  while ($current.Length -ge $absoluteRoot.Length) {
    if (Test-Path -LiteralPath $current) {
      $item = Get-Item -LiteralPath $current -Force
      if (($item.Attributes -band [System.IO.FileAttributes]::ReparsePoint) -ne 0) {
        throw "Owned path contains a link: $current"
      }
    }
    $current = Split-Path -Parent $current
  }
}

function Assert-Version([string]$Name, [string]$Actual, [string]$Expected) {
  if ($Actual.Trim() -cne $Expected) {
    throw "$Name version mismatch: expected $Expected; found $Actual"
  }
}

function Get-OutputFiles([string]$Root, [string[]]$ExcludedFiles = @()) {
  $files = New-Object 'System.Collections.Generic.Dictionary[string,string]' ([System.StringComparer]::Ordinal)
  if (Test-Path -LiteralPath $Root -PathType Container) {
    foreach ($file in Get-ChildItem -LiteralPath $Root -Recurse -File -Force) {
      Assert-OwnedPath $file.FullName $Root
      $relative = $file.FullName.Substring($Root.Length + 1).Replace('\', '/')
      if ($relative -cnotin $ExcludedFiles) {
        $files.Add($relative, (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash)
      }
    }
  }
  return ,$files
}

function Sync-Output([string]$Generated, [string]$Destination, [string[]]$ExcludedFiles = @()) {
  $expected = Get-OutputFiles $Generated
  $current = Get-OutputFiles $Destination $ExcludedFiles
  $differences = New-Object 'System.Collections.Generic.List[string]'
  foreach ($relative in $expected.Keys) {
    if (-not $current.ContainsKey($relative)) {
      $differences.Add("missing: $Destination/$relative")
    } elseif ($current[$relative] -cne $expected[$relative]) {
      $differences.Add("stale: $Destination/$relative")
    }
  }
  foreach ($relative in $current.Keys) {
    if (-not $expected.ContainsKey($relative)) {
      $differences.Add("extra: $Destination/$relative")
    }
  }
  if ($Check) {
    return $differences.ToArray()
  }
  foreach ($relative in $current.Keys) {
    if (-not $expected.ContainsKey($relative)) {
      $target = Join-Path $Destination $relative
      Assert-OwnedPath $target $Destination
      Remove-Item -LiteralPath $target -Force
    }
  }
  foreach ($relative in $expected.Keys) {
    $target = Join-Path $Destination $relative
    Assert-OwnedPath $target $Destination
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $target) | Out-Null
    Copy-Item -LiteralPath (Join-Path $Generated $relative) -Destination $target -Force
  }
}

Push-Location $repoRoot
try {
  Assert-OwnedPath $stageParent $repoRoot
  Assert-OwnedPath $rustOut $repoRoot
  Assert-OwnedPath $typescriptOut $repoRoot
  Assert-OwnedPath $schemaOut $repoRoot
  $buf = (Get-Command buf -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source
  $prost = (Get-Command protoc-gen-prost -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source
  $jsonschema = (Get-Command protoc-gen-jsonschema -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source
  $node = (Get-Command node -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source
  $rustfmt = (Get-Command rustfmt -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source
  $esPlugin = Join-Path $repoRoot 'frontend/node_modules/@bufbuild/protoc-gen-es/bin/protoc-gen-es'
  Assert-Version 'buf' (& $buf --version) $versions.buf
  if ($LASTEXITCODE -ne 0) { throw 'Unable to inspect buf version' }
  Assert-Version 'protoc-gen-prost' (& $prost --version) $versions.protocGenProst
  if ($LASTEXITCODE -ne 0) { throw 'Unable to inspect protoc-gen-prost version' }
  Assert-Version 'protoc-gen-jsonschema' (& $jsonschema --version) $versions.protocGenJsonschema
  if ($LASTEXITCODE -ne 0) { throw 'Unable to inspect protoc-gen-jsonschema version' }
  Assert-Version 'protoc-gen-es' (& $node $esPlugin --version) "protoc-gen-es v$($versions.protocGenEs)"
  if ($LASTEXITCODE -ne 0) { throw 'Unable to inspect protoc-gen-es version' }

  Assert-OwnedPath $stageRoot $stageParent
  New-Item -ItemType Directory -Path $stageRoot -Force | Out-Null
  & $buf generate --template buf.gen.yaml --output $stageRoot
  if ($LASTEXITCODE -ne 0) { throw 'buf generate failed' }
  & $buf build --as-file-descriptor-set --exclude-source-info -o (Join-Path $stageRoot 'schema/meow-descriptor.bin')
  if ($LASTEXITCODE -ne 0) { throw 'buf build descriptor set failed' }
  $generatedRust = Join-Path $stageRoot 'rust-modules'
  New-Item -ItemType Directory -Path $generatedRust | Out-Null
  foreach ($file in Get-ChildItem -LiteralPath (Join-Path $stageRoot 'rust') -File -Filter '*.rs') {
    $relative = $file.BaseName.Replace('.', [System.IO.Path]::DirectorySeparatorChar) + '.rs'
    $target = Join-Path $generatedRust $relative
    Assert-OwnedPath $target $generatedRust
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $target) | Out-Null
    Move-Item -LiteralPath $file.FullName -Destination $target
    & $rustfmt --edition 2021 $target
    if ($LASTEXITCODE -ne 0) { throw "rustfmt failed: $relative" }
  }
  $generatedTypescript = Join-Path $stageRoot 'ts'
  foreach ($file in Get-ChildItem -LiteralPath $generatedTypescript -Recurse -File -Filter '*.ts') {
    & $node (Join-Path $repoRoot 'frontend/node_modules/prettier/bin/prettier.cjs') `
      --config (Join-Path $repoRoot 'frontend/.prettierrc.json') `
      --ignore-path (Join-Path $repoRoot 'frontend/.prettierignore') --write $file.FullName
    if ($LASTEXITCODE -ne 0) { throw "Formatting generated TypeScript module failed: $($file.Name)" }
    $text = [System.IO.File]::ReadAllText($file.FullName)
    $normalized = $text.TrimEnd("`r", "`n") + "`n"
    if ($normalized -cne $text) {
      [System.IO.File]::WriteAllText($file.FullName, $normalized, (New-Object System.Text.UTF8Encoding($false)))
    }
  }
  $differences = @(
    Sync-Output $generatedRust $rustOut @('mod.rs', 'meow/mod.rs', 'meow/structure/mod.rs')
    Sync-Output $generatedTypescript $typescriptOut
    Sync-Output (Join-Path $stageRoot 'schema') $schemaOut
  )
  if ($differences.Count -gt 0) {
    throw "Generated proto output differs from its schema:`n$($differences -join "`n")"
  }
  if ($Check) {
    Write-Host 'Proto generated output matches its schema'
  } else {
    Write-Host 'Proto generation completed'
  }
} finally {
  Pop-Location
  if (Test-Path -LiteralPath $stageRoot) {
    Assert-OwnedPath $stageRoot $stageParent
    Remove-Item -LiteralPath $stageRoot -Recurse -Force
  }
}
