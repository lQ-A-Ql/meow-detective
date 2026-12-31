#Requires -Version 5.1

param(
    [string]$FixtureRoot = $env:FORENSICS_PVE_CLUSTER_ROOT,
    [string]$RetainCaseRoot = $env:FORENSICS_PVE_CASE_OUTPUT_ROOT,
    [string]$ExistingRbdCaseRoot = $env:FORENSICS_PVE_RBD_CASE_ROOT,
    [string]$TestExecutable,
    [switch]$RequireFixture,
    [switch]$DeepParentHash,
    [switch]$ColdArtifactReplay,
    [switch]$CatalogRebuild,
    [ValidateRange(1, 5400)]
    [int]$TimeoutSeconds = $(if ([string]::IsNullOrWhiteSpace($ExistingRbdCaseRoot)) { 5400 } else { 1800 }),
    [ValidateRange(1, 64)]
    [int]$TestCpuCapacity = [Math]::Min(64, [int][Math]::Ceiling([Environment]::ProcessorCount * 0.75))
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$expectedMembers = [string[]]@(
    "server01/server01-disk01.E01",
    "server01/server01-disk02.E01",
    "server02/server02-disk01.E01",
    "server02/server02-disk02.E01",
    "server03/server03-disk01.E01",
    "server03/server03-disk02.E01"
)
$fullImportTestName = "commands::import::tests::real_pve_cluster_import_attempts_every_member_and_isolates_source_databases"
$retainedRbdTestName = "commands::import::tests::real_pve_rbd_materializes_vm_tree_from_retained_cluster"

function Test-PrimaryClusterImage {
    param([Parameter(Mandatory = $true)][System.IO.FileInfo]$File)

    $extension = $File.Extension.TrimStart(".").ToLowerInvariant()
    if ($extension -match "^e\d{2}$" -and $extension -ne "e01") {
        return $false
    }
    return $extension -in @("e01", "ewf", "raw", "dd", "img")
}

function Get-FixtureRelativePath {
    param(
        [Parameter(Mandatory = $true)][string]$Root,
        [Parameter(Mandatory = $true)][string]$Path
    )

    $normalizedRoot = [System.IO.Path]::GetFullPath($Root).TrimEnd([char[]]@("\", "/"))
    $normalizedPath = [System.IO.Path]::GetFullPath($Path)
    $prefix = $normalizedRoot + [System.IO.Path]::DirectorySeparatorChar
    if (-not $normalizedPath.StartsWith($prefix, [System.StringComparison]::OrdinalIgnoreCase)) {
        throw "PVE fixture member is outside the fixture root: $normalizedPath"
    }
    return $normalizedPath.Substring($prefix.Length).Replace("\", "/")
}

$projectRoot = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot "..")).Path
. (Join-Path $PSScriptRoot "lib/RustGuard.Common.ps1")

$testName = $fullImportTestName
$timeoutContext = "real six-member PVE cluster import regression"
$useRetainedCase = -not [string]::IsNullOrWhiteSpace($ExistingRbdCaseRoot)
if ($useRetainedCase) {
    $resolvedRbdCaseRoot = [System.IO.Path]::GetFullPath($ExistingRbdCaseRoot)
    if (-not (Test-Path -LiteralPath (Join-Path $resolvedRbdCaseRoot "app.db") -PathType Leaf)) {
        throw "FORENSICS_PVE_RBD_CASE_ROOT must contain an existing app.db: $resolvedRbdCaseRoot"
    }
    $env:FORENSICS_PVE_RBD_CASE_ROOT = $resolvedRbdCaseRoot
    if ($CatalogRebuild -and $ColdArtifactReplay) {
        throw "-CatalogRebuild and -ColdArtifactReplay are mutually exclusive."
    }
    if ($CatalogRebuild) {
        $env:FORENSICS_PVE_RBD_CATALOG_REBUILD = "1"
        Write-Host "Catalog rebuild mode is enabled; the retained case must not contain a derived RBD source."
    } else {
        $env:FORENSICS_PVE_RBD_REQUIRE_READY = "1"
    }
    if ($DeepParentHash) {
        $env:FORENSICS_PVE_RBD_DEEP_PARENT_HASH = "1"
    }
    if ($ColdArtifactReplay) {
        $env:FORENSICS_PVE_RBD_COLD_ARTIFACT_REPLAY = "1"
        Write-Host "Cold artifact replay is enabled; the disposable retained derived source will be mutated."
    }
    $testName = $retainedRbdTestName
    $timeoutContext = if ($CatalogRebuild) {
        "retained PVE RBD Catalog rebuild regression"
    } else {
        "retained PVE RBD tree and preview regression"
    }
    Write-Host "Using retained PVE RBD case: $resolvedRbdCaseRoot"
} else {
    if ([string]::IsNullOrWhiteSpace($FixtureRoot) -or
        -not (Test-Path -LiteralPath $FixtureRoot -PathType Container)) {
        $message = "FORENSICS_PVE_CLUSTER_ROOT is not set to a readable PVE cluster fixture directory."
        if ($RequireFixture -or -not [string]::IsNullOrWhiteSpace($FixtureRoot)) {
            throw $message
        }
        Write-Host "SKIP: $message"
        exit 0
    }

    $resolvedFixtureRoot = (Resolve-Path -LiteralPath $FixtureRoot).Path
    $fixtureMembers = [string[]]@(
        Get-ChildItem -LiteralPath $resolvedFixtureRoot -Recurse -File -ErrorAction Stop |
            Where-Object { Test-PrimaryClusterImage -File $_ } |
            ForEach-Object {
                if ($_.Length -le 0) {
                    throw "PVE fixture member is empty: $($_.FullName)"
                }
                Get-FixtureRelativePath -Root $resolvedFixtureRoot -Path $_.FullName
            }
    )
    [System.Array]::Sort($fixtureMembers, [System.StringComparer]::OrdinalIgnoreCase)

    $fixtureMatches = $fixtureMembers.Count -eq $expectedMembers.Count
    if ($fixtureMatches) {
        for ($index = 0; $index -lt $expectedMembers.Count; $index++) {
            if ($fixtureMembers[$index] -cne $expectedMembers[$index]) {
                $fixtureMatches = $false
                break
            }
        }
    }
    if (-not $fixtureMatches) {
        throw @"
PVE fixture preflight failed. The planner-visible primary image set must be exactly:
$($expectedMembers -join [Environment]::NewLine)
Actual:
$($fixtureMembers -join [Environment]::NewLine)
"@
    }
    $env:FORENSICS_PVE_CLUSTER_ROOT = $resolvedFixtureRoot
}

$startInfo = New-Object System.Diagnostics.ProcessStartInfo
if ([string]::IsNullOrWhiteSpace($TestExecutable)) {
    $cargo = Get-Command cargo -CommandType Application -ErrorAction Stop | Select-Object -First 1
    $startInfo.FileName = $cargo.Source
    $startInfo.Arguments = "test --profile bench-debug -p forensics-desktop --lib $testName -- --ignored --exact --nocapture --test-threads=1"
} else {
    $startInfo.FileName = (Resolve-Path -LiteralPath $TestExecutable).Path
    $startInfo.Arguments = "$testName --ignored --exact --nocapture --test-threads=1"
}
$startInfo.WorkingDirectory = $projectRoot
$startInfo.UseShellExecute = $false
$startInfo.CreateNoWindow = $true
$startInfo.RedirectStandardOutput = $true
$startInfo.RedirectStandardError = $true
$startInfo.Environment["FORENSICS_PVE_TEST_CPU_CAPACITY"] = $TestCpuCapacity.ToString()
if (-not [string]::IsNullOrWhiteSpace($RetainCaseRoot)) {
    $retainedRoot = [System.IO.Path]::GetFullPath($RetainCaseRoot)
    $startInfo.Environment["FORENSICS_PVE_CASE_OUTPUT_ROOT"] = $retainedRoot
    Write-Host "Retaining derived PVE case under: $retainedRoot"
}

if (-not $useRetainedCase) {
    Write-Host "PVE fixture preflight passed in exact import order:"
    $expectedMembers | ForEach-Object { Write-Host "  $_" }
}
Write-Host "Running test scheduler regression ($timeoutContext) with timeout ${TimeoutSeconds}s: CPU=$TestCpuCapacity; $([IO.Path]::GetFileName($startInfo.FileName)) $($startInfo.Arguments)"

$result = Invoke-RustGuardProcess `
    -StartInfo $startInfo `
    -TimeoutMilliseconds ($TimeoutSeconds * 1000) `
    -TimeoutContext $timeoutContext
if (-not [string]::IsNullOrEmpty($result.Stdout)) {
    [Console]::Out.Write($result.Stdout)
}
if (-not [string]::IsNullOrEmpty($result.Stderr)) {
    [Console]::Error.Write($result.Stderr)
}
if ($result.ExitCode -ne 0) {
    exit $result.ExitCode
}
if ($result.Stdout -notmatch '(?m)^test result: ok\. 1 passed; 0 failed;') {
    throw "Expected exactly one passing test for $testName"
}
