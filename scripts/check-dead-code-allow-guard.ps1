# Requires -Version 7
<#
.SYNOPSIS
  CI guard: fail if production Rust source files contain #[allow(dead_code)].
.DESCRIPTION
  Dead-code allowances are acceptable inside integration tests, unit tests,
  benches, examples, and vendored third-party crates. This script scans the
  workspace source tree and fails when any production .rs file still carries
  an explicit #[allow(dead_code)] attribute.
#>
$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
$offenders = @()

$prunedDirectories = [System.Collections.Generic.HashSet[string]]::new(
    [string[]]@(
        'tests',
        'benches',
        'examples',
        'evtx-patched',
        'vendor',
        'target',
        '.claude',
        '.codex',
        '.codex-tmp',
        '.git',
        'output',
        'node_modules',
        'coverage',
        'frontend',
        'testdata'
    ),
    [System.StringComparer]::OrdinalIgnoreCase
)

$pendingDirs = [System.Collections.Generic.Queue[string]]::new()
$pendingDirs.Enqueue($repoRoot)
while ($pendingDirs.Count -gt 0) {
    $currentDir = $pendingDirs.Dequeue()
    foreach ($file in [System.IO.Directory]::EnumerateFiles($currentDir, '*.rs')) {
        $matches = Select-String -LiteralPath $file -Pattern '#\[allow\s*\(\s*dead_code\s*\)\]' -ErrorAction SilentlyContinue
        if ($matches) {
            $offenders += $file.Substring($repoRoot.Length + 1)
        }
    }
    foreach ($childDir in [System.IO.Directory]::EnumerateDirectories($currentDir)) {
        $name = [System.IO.Path]::GetFileName($childDir)
        if (-not $prunedDirectories.Contains($name)) {
            $pendingDirs.Enqueue($childDir)
        }
    }
}

if ($offenders.Count -gt 0) {
    Write-Host "ERROR: #[allow(dead_code)] found in production source files:" -ForegroundColor Red
    $offenders | Sort-Object | ForEach-Object { Write-Host "  $_" }
    exit 1
}

Write-Host "OK: no #[allow(dead_code)] attributes in production source files."
