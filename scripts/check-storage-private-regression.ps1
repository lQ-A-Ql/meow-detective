#Requires -Version 7.0

param(
    [Parameter(Mandatory)][ValidateSet('Raid', 'Pve')][string]$Sample,
    [Parameter(Mandatory)][string]$FixtureRoot,
    [ValidateSet('Import', 'PreparedRbd')][string]$Mode = 'Import',
    [string]$ExistingCaseRoot = '',
    [string]$OutputRoot = '',
    [ValidateRange(1, 30)][int]$TimeoutMinutes = 30
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'lib/PrivateSampleProcess.ps1')
$repository = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '..')).Path
$fixture = (Resolve-Path -LiteralPath $FixtureRoot).Path
if ($Mode -eq 'PreparedRbd') {
    if ($Sample -ne 'Pve') { throw 'Prepared RBD validation requires the PVE sample.' }
    $ExistingCaseRoot = (Resolve-Path -LiteralPath $ExistingCaseRoot).Path
    if (-not (Test-Path -LiteralPath (Join-Path $ExistingCaseRoot 'app.db') -PathType Leaf)) {
        throw 'Prepared RBD validation requires a retained case database.'
    }
}
if (-not (Test-Path -LiteralPath $fixture -PathType Container)) {
    throw 'Private collection fixture must be a readable directory.'
}
$expected = if ($Sample -eq 'Raid') {
    @('server001.e01', 'server002.e01', 'server003.e01', 'server004.e01')
} else {
    @(
        'server01/server01-disk01.E01', 'server01/server01-disk02.E01',
        'server02/server02-disk01.E01', 'server02/server02-disk02.E01',
        'server03/server03-disk01.E01', 'server03/server03-disk02.E01'
    )
}
$actual = @(
    Get-ChildItem -LiteralPath $fixture -Recurse -File |
        Where-Object { $_.Extension -ieq '.e01' } |
        ForEach-Object {
            if ($_.Length -le 0) { throw "Empty collection member: $($_.FullName)" }
            [IO.Path]::GetRelativePath($fixture, $_.FullName).Replace('\', '/')
        } | Sort-Object
)
if (Compare-Object -ReferenceObject $expected -DifferenceObject $actual -CaseSensitive) {
    throw 'Private collection primary image inventory does not match the selected sample.'
}
if ([string]::IsNullOrWhiteSpace($OutputRoot)) {
    $OutputRoot = Join-Path $repository 'target/test-workspaces'
}
$runRoot = Join-Path ([IO.Path]::GetFullPath($OutputRoot)) (
    '{0}-{1}' -f $Sample.ToLowerInvariant(), [Guid]::NewGuid().ToString('N').Substring(0, 8))
$scratch = Join-Path $runRoot 'scratch'
$caseOutput = Join-Path $runRoot 'case'
New-Item -ItemType Directory -Force -Path $scratch, $caseOutput | Out-Null
$vcvars = 'C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat'
if (-not (Test-Path -LiteralPath $vcvars -PathType Leaf)) { throw 'Visual Studio developer environment is required.' }
$cargo = (Get-Command cargo -CommandType Application | Select-Object -First 1).Source
$start = [Diagnostics.ProcessStartInfo]::new()
$start.FileName = $env:ComSpec
$start.WorkingDirectory = $repository
$start.Arguments = '/d /c call "{0}" >nul && "{1}" build --release -p containers-bolt --bin meow-bolt-worker -j 2 && "{1}" test --release -p forensics-desktop --lib --no-run --message-format=json -j 2' -f $vcvars, $cargo
$start.Environment['TEMP'] = $scratch
$start.Environment['TMP'] = $scratch
Write-Host "STORAGE_SAMPLE_BUILD sample=$Sample run=$runRoot"
$build = Invoke-PrivateSampleProcess -StartInfo $start -LogRoot (Join-Path $runRoot 'build') -TimeoutMinutes $TimeoutMinutes
if ($build.status -ne 'passed') {
    $build | ConvertTo-Json -Depth 5
    exit $(if ($build.status -eq 'timedOut') { 124 } else { $build.exitCode })
}
$artifacts = @(
    Get-Content -LiteralPath $build.stdout | ForEach-Object {
        $record = $_ | ConvertFrom-Json
        if ($record.reason -eq 'compiler-artifact' -and
            $record.target.name -eq 'forensics_desktop_lib' -and
            $record.profile.test -and $null -ne $record.executable) {
            $record.executable
        }
    }
)
if ($artifacts.Count -ne 1) { throw 'Expected exactly one compiled desktop test executable.' }
$testExecutable = Join-Path $runRoot ([IO.Path]::GetFileName($artifacts[0]))
Copy-Item -LiteralPath $artifacts[0] -Destination $testExecutable
$symbols = [IO.Path]::ChangeExtension($artifacts[0], '.pdb')
if (Test-Path -LiteralPath $symbols -PathType Leaf) {
    Copy-Item -LiteralPath $symbols -Destination (Join-Path $runRoot ([IO.Path]::GetFileName($symbols)))
}
$test = [Diagnostics.ProcessStartInfo]::new()
$test.FileName = $testExecutable
$test.WorkingDirectory = $repository
$test.Environment['TEMP'] = $scratch
$test.Environment['TMP'] = $scratch
$test.Environment['RUST_LOG'] = 'info'
$targetRoot = if ([string]::IsNullOrWhiteSpace($env:CARGO_TARGET_DIR)) {
    Join-Path $repository 'target'
} else { [IO.Path]::GetFullPath($env:CARGO_TARGET_DIR, $repository) }
$test.Environment['FORENSICS_BOLT_READER_EXE'] = Join-Path $targetRoot 'release/meow-bolt-worker.exe'
foreach ($name in @(
    'FORENSICS_TEST_CPU_CAPACITY', 'FORENSICS_TEST_MEMORY_CAPACITY_MB',
    'FORENSICS_TEST_CLUSTER_MEMBER_CAP', 'FORENSICS_TEST_MEMBER_WORKER_CAP'
)) {
    [void]$test.Environment.Remove($name)
}
$testName = if ($Mode -eq 'PreparedRbd') {
    $test.Environment['FORENSICS_PVE_RBD_CASE_ROOT'] = $ExistingCaseRoot
    'commands::import::background_job::tests::rbd_prepared_private::retained_rbd_prepared_contexts_reuse_runtime_and_preserve_complete_file_bytes'
} elseif ($Sample -eq 'Raid') {
    $test.Environment['FORENSICS_RAID_E01_ROOT'] = $fixture
    $test.Environment['FORENSICS_RAID_CASE_OUTPUT_ROOT'] = $caseOutput
    'commands::import::background_job::tests::raid_private::real_raid_collection_import_matches_native_md_oracles_and_finishes_processing'
} else {
    $test.Environment['FORENSICS_PVE_CLUSTER_ROOT'] = $fixture
    $test.Environment['FORENSICS_PVE_CASE_OUTPUT_ROOT'] = $caseOutput
    'commands::import::background_job::tests::real_pve_cluster_import_attempts_every_member_and_isolates_source_databases'
}
$test.Arguments = "$testName --ignored --exact --nocapture --test-threads=1"
Write-Host "STORAGE_SAMPLE_START sample=$Sample run=$runRoot timeoutMinutes=$TimeoutMinutes"
$run = Invoke-PrivateSampleProcess -StartInfo $test -LogRoot (Join-Path $runRoot 'test') -TimeoutMinutes $TimeoutMinutes
if ($run.status -eq 'passed' -and
    -not (Select-String -LiteralPath $run.stdout -Pattern '^test result: ok\. 1 passed; 0 failed;' -Quiet)) {
    $run.status = 'failed'
    $run.exitCode = 1
    $run | ConvertTo-Json -Depth 5 |
        Set-Content -LiteralPath (Join-Path $runRoot 'test/result.json') -Encoding utf8
}
$result = [ordered]@{
    sample = $Sample
    mode = $Mode
    fixtureRoot = $fixture
    caseRoot = if ($Mode -eq 'PreparedRbd') { $ExistingCaseRoot } else {
        Join-Path $caseOutput $(if ($Sample -eq 'Raid') { 'raid' } else { 'pve-cluster-case' })
    }
    profile = 'Release'
    testName = $testName
    executableSha256 = (Get-FileHash -LiteralPath $testExecutable -Algorithm SHA256).Hash.ToLowerInvariant()
    build = $build
    test = $run
}
$result | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $runRoot 'result.json') -Encoding utf8
$result | ConvertTo-Json -Depth 8
if ($run.status -eq 'timedOut') { exit 124 }
exit $run.exitCode
