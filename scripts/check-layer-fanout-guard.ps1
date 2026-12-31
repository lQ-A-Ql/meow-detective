# Requires -Version 5.1
<#
.SYNOPSIS
  Enforce Stage 4 workspace production dependency boundaries.
.DESCRIPTION
  Uses the bounded shared cargo metadata --no-deps entry point. Only package IDs
  in workspace_members are graph nodes, including evtx; names are never IDs.
  A dependency's canonical absolute path and package name identify its workspace
  destination. rename is a diagnostic alias, never an ownership exemption.

  Production means the union of declared normal (Cargo kind=null) and build
  dependencies across ALL target cfgs, optional features and workspace members.
  Build edges are required to produce the artifact, so they count toward BOTH
  desktop fanout and longest path; diagnostics label them build. Dev-only edges
  never enter this graph. This is a conservative architecture graph, not one
  host/feature build's resolved graph. No cfg or feature evaluation is attempted.
  Repeated target/kind/alias declarations share one directed package edge and one
  fanout slot, while every distinct declaration is retained in diagnostics.
  External/nonmember packages, even similarly named registry or patched image-*
  packages, are outside the workspace graph.

  Desktop allows exactly the ten named package identities below, with at most
  ten distinct direct workspace destinations. The service boundary owners may
  depend on workspace fs-*/image-* packages. The image-access adapter owns
  only the fs-lvm and image-e01 format edges. The source kernel owns neither.
  Current filesystem/image drivers and platform artifact parsers are explicitly
  classified below; neither category receives a blanket owner exemption. A new
  driver-to-driver or platform-parser-to-driver edge needs an approved exact
  boundary decision. Unspecified edges fail with both identities for review.

  Longest paths count NODES (one isolated package = one node), and must be <=10.
  Cycles, malformed metadata and ambiguous identities fail closed. Cycle and
  depth failures include every edge of the offending path with kind/alias/cfg.
  No baseline, fallback, source scan, integration wiring or real evidence access.
  -SelfTest exercises the same pure graph/policy functions with in-memory Cargo
  metadata; it starts no Cargo process and creates no scratch files.
#>
param([switch]$SelfTest)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
. (Join-Path $PSScriptRoot 'lib/RustGuard.Common.ps1')

$script:LayerDesktopNames = @(
  'app-services', 'transport', 'domain', 'mcp-adapter', 'portable-updater',
  'infrastructure', 'evidence-mount', 'physical-mount', 'evidence-emulation',
  'emulation-services'
)
$script:LayerBoundaryOwners = @('evidence-access', 'evidence-block', 'ceph-reconstruction')
$script:LayerUpperServices = @('app-services', 'import-core', 'structure-runtime', 'source-reconstruction', 'emulation-services')
# Actual workspace drivers at Stage 4; this inventory grants no outbound bypass.
$script:LayerDriverNames = @(
  'fs-ntfs', 'fs-fat', 'fs-exfat', 'fs-ext4', 'fs-f2fs', 'fs-erofs',
  'fs-btrfs', 'fs-xfs', 'fs-lvm', 'image-e01', 'image-android', 'image-inspection', 'image-access'
)
$script:LayerPlatformParsers = @('artifacts-android', 'artifacts-windows', 'artifacts-browser', 'artifacts-linux')
# Current fs-ntfs -> image-e01 and analysis-core -> fs-ntfs/image-e01
# declarations are dev-only, not evidence for a production owner exemption.
# Pending examples if promoted/introduced: fs-ntfs -> image-e01 and
# artifacts-windows -> fs-ntfs. Each needs an exact owner decision; both fail.

function Assert-LayerMetadataFields {
  param($Value, [string[]]$Fields, [string]$Context)
  if ($null -eq $Value) { throw "Layer graph metadata: null $Context" }
  foreach ($field in $Fields) {
    if ($Value.PSObject.Properties.Name -cnotcontains $field) {
      throw "Layer graph metadata: $Context is missing $field"
    }
  }
}

function Get-LayerDependencyGraph {
  param([Parameter(Mandatory = $true)]$Metadata, [string]$Root = $repoRoot)

  Assert-LayerMetadataFields $Metadata @('workspace_root', 'workspace_members', 'packages') 'document'
  $rootPath = [System.IO.Path]::GetFullPath($Root).TrimEnd([char[]]@('\', '/'))
  if ([string]::IsNullOrWhiteSpace([string]$Metadata.workspace_root) -or
      -not [System.IO.Path]::IsPathRooted([string]$Metadata.workspace_root) -or
      -not ([System.IO.Path]::GetFullPath([string]$Metadata.workspace_root).TrimEnd([char[]]@('\', '/'))).Equals(
        $rootPath, (Get-RustGuardFileSystemStringComparison))) {
    throw 'Layer graph metadata: workspace_root does not match the requested repository'
  }
  if (@($Metadata.workspace_members).Count -eq 0 -or $null -eq $Metadata.workspace_members -or
      $null -eq $Metadata.packages) {
    throw 'Layer graph metadata: workspace_members/packages must not be null or empty'
  }

  $allPackages = New-RustGuardOrdinalDictionary
  foreach ($package in @($Metadata.packages)) {
    Assert-LayerMetadataFields $package @('id') 'package'
    $id = [string]$package.id
    if ([string]::IsNullOrWhiteSpace($id) -or $allPackages.ContainsKey($id)) {
      throw "Layer graph metadata: empty or duplicate package id '$id'"
    }
    $allPackages.Add($id, $package)
  }
  $nodes = New-RustGuardOrdinalDictionary
  $byRoot = New-RustGuardFileIdentityDictionary
  foreach ($memberValue in @($Metadata.workspace_members)) {
    $id = [string]$memberValue
    if ([string]::IsNullOrWhiteSpace($id) -or -not $allPackages.ContainsKey($id)) {
      throw "Layer graph metadata: workspace member has no package record '$id'"
    }
    if ($nodes.ContainsKey($id)) { throw "Layer graph metadata: duplicate workspace member '$id'" }
    $package = $allPackages[$id]
    Assert-LayerMetadataFields $package @('name', 'manifest_path', 'dependencies') "workspace package '$id'"
    if ([string]::IsNullOrWhiteSpace([string]$package.name) -or
        [string]::IsNullOrWhiteSpace([string]$package.manifest_path) -or
        -not [System.IO.Path]::IsPathRooted([string]$package.manifest_path) -or
        $null -eq $package.dependencies) {
      throw "Layer graph metadata: invalid name, manifest_path or dependencies for '$id'"
    }
    $manifest = [System.IO.Path]::GetFullPath([string]$package.manifest_path)
    if ([System.IO.Path]::GetFileName($manifest) -cne 'Cargo.toml') {
      throw "Layer graph metadata: workspace manifest must be Cargo.toml for '$id'"
    }
    $relative = Get-RustGuardRepositoryRelativePath -RepoRoot $rootPath -FullName $manifest
    $unitRoot = [System.IO.Path]::GetDirectoryName($manifest).TrimEnd([char[]]@('\', '/'))
    if ($byRoot.ContainsKey($unitRoot)) {
      throw "Layer graph metadata: duplicate workspace package root '$unitRoot' ($id and $($byRoot[$unitRoot].Id))"
    }
    $node = [PSCustomObject]@{
      Id=$id; Name=[string]$package.name; Package=$package
      Manifest=$manifest; RelativeManifest=$relative; UnitRoot=$unitRoot
      Forward=(New-RustGuardOrdinalDictionary)
    }
    $nodes.Add($id, $node)
    $byRoot.Add($unitRoot, $node)
  }

  $edges = New-Object System.Collections.Generic.List[object]
  foreach ($id in (Get-RustGuardOrdinalSortedStrings -Values ([string[]]@($nodes.Keys)))) {
    $node = $nodes[$id]
    foreach ($dependency in @($node.Package.dependencies)) {
      Assert-LayerMetadataFields $dependency @('name', 'rename', 'kind', 'target', 'optional', 'source') "dependency of '$id'"
      if ([string]::IsNullOrWhiteSpace([string]$dependency.name) -or
          ($null -ne $dependency.rename -and [string]::IsNullOrWhiteSpace([string]$dependency.rename)) -or
          ($null -ne $dependency.target -and [string]::IsNullOrWhiteSpace([string]$dependency.target)) -or
          $dependency.optional -isnot [bool]) {
        throw "Layer graph metadata: invalid dependency name/rename/target/optional in '$id'"
      }
      $kind = if ($null -eq $dependency.kind) { 'normal' } else { [string]$dependency.kind }
      if ($kind -cnotin @('normal', 'build', 'dev')) {
        throw "Layer graph metadata: unsupported dependency kind '$kind' in '$id'"
      }
      if ($kind -ceq 'dev') { continue }
      # --no-deps metadata still supplies resolved absolute path dependencies.
      # Do not infer an internal edge from a name, alias or package-ID spelling.
      $dependencyPath = if ($dependency.PSObject.Properties.Name -ccontains 'path') { $dependency.path } else { $null }
      if ($null -eq $dependencyPath) { continue }
      if ([string]::IsNullOrWhiteSpace([string]$dependencyPath) -or
          -not [System.IO.Path]::IsPathRooted([string]$dependencyPath)) {
        throw "Layer graph metadata: non-absolute dependency path in '$id' ($($dependency.name))"
      }
      $destinationRoot = [System.IO.Path]::GetFullPath([string]$dependencyPath).TrimEnd([char[]]@('\', '/'))
      if (-not $byRoot.ContainsKey($destinationRoot)) { continue }
      $destination = $byRoot[$destinationRoot]
      if ([string]$dependency.name -cne $destination.Name -or $null -ne $dependency.source) {
        throw "Layer graph metadata: dependency package identity mismatch: $id -> $($destination.Id); name=$($dependency.name), path=$destinationRoot, source=$($dependency.source)"
      }
      $alias = if ($null -eq $dependency.rename) { [string]$dependency.name } else { [string]$dependency.rename }
      $target = if ($null -eq $dependency.target) { 'all targets' } else { [string]$dependency.target }
      if (-not $node.Forward.ContainsKey($destination.Id)) {
        $edge = [PSCustomObject]@{
          From=$node.Id; To=$destination.Id
          Declarations=(New-RustGuardOrdinalDictionary)
        }
        $node.Forward.Add($destination.Id, $edge)
        $edges.Add($edge)
      }
      $edge = $node.Forward[$destination.Id]
      # NUL separators cannot appear in Cargo names or cfg expressions.
      $key = $kind + [char]0 + $alias + [char]0 + $target + [char]0 + [string]$dependency.optional
      if (-not $edge.Declarations.ContainsKey($key)) {
        $edge.Declarations.Add($key, [PSCustomObject]@{
          Kind=$kind; Alias=$alias; Target=$target; Optional=[bool]$dependency.optional
        })
      }
    }
  }
  return [PSCustomObject]@{ Nodes=$nodes; Edges=$edges; Root=$rootPath }
}

function Assert-LayerWorkspaceFiles {
  param([Parameter(Mandatory = $true)]$Graph)
  # Validate all members, including evtx; source-scanner exclusions do not apply
  # to dependency architecture. Shared metadata is the sole production input.
  foreach ($id in (Get-RustGuardOrdinalSortedStrings -Values ([string[]]@($Graph.Nodes.Keys)))) {
    $node = $Graph.Nodes[$id]
    if (-not (Test-Path -LiteralPath $node.Manifest -PathType Leaf) -or
        (Test-RustGuardPathContainsReparsePoint -RootPath $Graph.Root -TargetPath $node.Manifest)) {
      throw "Layer graph metadata: missing or redirected workspace manifest $($node.Manifest) (id=$id)"
    }
    [void](Read-RustGuardStrictUtf8Text -Path $node.Manifest)
  }
}

function Test-LayerOwnedPackage {
  param($Node, [string]$Name)
  return $Node.Name -ceq $Name -and $Node.RelativeManifest -ceq "crates/$Name/Cargo.toml"
}

function Get-LayerPackageRole {
  param($Node)
  foreach ($name in $script:LayerBoundaryOwners) {
    if (Test-LayerOwnedPackage $Node $name) { return 'approved service boundary owner' }
  }
  foreach ($name in $script:LayerDriverNames) {
    if (Test-LayerOwnedPackage $Node $name) { return 'filesystem/image driver (no outbound boundary exemption)' }
  }
  foreach ($name in $script:LayerPlatformParsers) {
    if (Test-LayerOwnedPackage $Node $name) { return 'platform artifact parser (no driver-owner exemption)' }
  }
  if ($script:LayerUpperServices -ccontains $Node.Name) { return 'specified upper service' }
  return 'other workspace package (no driver-owner exemption)'
}

function Format-LayerNode {
  param($Node)
  return "$($Node.Name) [id=$($Node.Id); manifest=$($Node.RelativeManifest)]"
}

function Format-LayerEdge {
  param($Graph, $Edge)
  $records = @(
    foreach ($key in (Get-RustGuardOrdinalSortedStrings -Values ([string[]]@($Edge.Declarations.Keys)))) {
      $declaration = $Edge.Declarations[$key]
      "kind=$($declaration.Kind), alias=$($declaration.Alias), target=$($declaration.Target), optional=$($declaration.Optional)"
    }
  )
  return "$(Format-LayerNode $Graph.Nodes[$Edge.From]) -> $(Format-LayerNode $Graph.Nodes[$Edge.To]) { $($records -join '; ') }"
}

function Format-LayerPath {
  param($Graph, [string[]]$Ids)
  $names = @($Ids | ForEach-Object { $Graph.Nodes[$_].Name })
  $lines = New-Object System.Collections.Generic.List[string]
  $lines.Add(($names -join ' -> '))
  for ($i = 0; $i -lt $Ids.Count - 1; $i++) {
    $lines.Add((Format-LayerEdge $Graph $Graph.Nodes[$Ids[$i]].Forward[$Ids[$i + 1]]))
  }
  if ($Ids.Count -eq 1) { $lines.Add((Format-LayerNode $Graph.Nodes[$Ids[0]])) }
  return $lines.ToArray() -join "`n  "
}

function Visit-LayerDependencyNode {
  param($Graph, [string]$Id, $States, $Stack, $Postorder, $Cycles)
  $States[$Id] = 1
  $Stack.Add($Id)
  foreach ($next in (Get-RustGuardOrdinalSortedStrings -Values ([string[]]@($Graph.Nodes[$Id].Forward.Keys)))) {
    if (-not $States.ContainsKey($next)) {
      Visit-LayerDependencyNode $Graph $next $States $Stack $Postorder $Cycles
    } elseif ([int]$States[$next] -eq 1) {
      $start = $Stack.IndexOf($next)
      $cycle = [string[]]@($Stack.GetRange($start, $Stack.Count - $start).ToArray()) + @($next)
      $Cycles.Add("[graph-cycle] production dependency cycle:`n  $(Format-LayerPath $Graph $cycle)")
    }
  }
  $Stack.RemoveAt($Stack.Count - 1)
  $States[$Id] = 2
  $Postorder.Add($Id)
}

function Get-LayerFanoutEvaluation {
  param([Parameter(Mandatory = $true)]$Graph)
  $violations = New-Object System.Collections.Generic.List[string]
  $desktopNodes = @($Graph.Nodes.Values | Where-Object { $_.Name -ceq 'forensics-desktop' })
  $desktopFanout = $null
  if ($desktopNodes.Count -ne 1 -or
      ($desktopNodes.Count -eq 1 -and $desktopNodes[0].RelativeManifest -cne 'apps/desktop/src-tauri/Cargo.toml')) {
    $violations.Add('[desktop-identity] expected exactly one forensics-desktop at apps/desktop/src-tauri/Cargo.toml')
  } else {
    $desktop = $desktopNodes[0]
    $desktopFanout = $desktop.Forward.Count
    if ($desktopFanout -gt 10) {
      $details = @(
        foreach ($next in (Get-RustGuardOrdinalSortedStrings -Values ([string[]]@($desktop.Forward.Keys)))) {
          Format-LayerEdge $Graph $desktop.Forward[$next]
        }
      )
      $violations.Add("[desktop-fanout] forensics-desktop has $desktopFanout distinct production workspace destinations; limit=10:`n  $($details -join "`n  ")")
    }
    foreach ($next in (Get-RustGuardOrdinalSortedStrings -Values ([string[]]@($desktop.Forward.Keys)))) {
      $target = $Graph.Nodes[$next]
      if ($script:LayerDesktopNames -cnotcontains $target.Name -or
          -not (Test-LayerOwnedPackage $target $target.Name)) {
        $violations.Add("[desktop-allowlist] forbidden desktop destination: $(Format-LayerEdge $Graph $desktop.Forward[$next])")
      }
    }
  }

  foreach ($edge in $Graph.Edges) {
    $source = $Graph.Nodes[$edge.From]
    $destination = $Graph.Nodes[$edge.To]
    if ($destination.Name -cnotmatch '^(fs-|image-)') { continue }
    $role = Get-LayerPackageRole $source
    if ($role -ceq 'approved service boundary owner') { continue }
    if ((Test-LayerOwnedPackage $source 'image-access') -and
        ((Test-LayerOwnedPackage $destination 'fs-lvm') -or (Test-LayerOwnedPackage $destination 'image-e01'))) { continue }
    $pending = if ($script:LayerUpperServices -ccontains $source.Name) {
      'The specified upper service must use evidence-access.'
    } else {
      'Unapproved owner edge: confirm this exact package pair before changing policy; no category-wide exemption is allowed.'
    }
    $violations.Add("[service-boundary] $role directly depends on a filesystem/image workspace package. $pending $(Format-LayerEdge $Graph $edge)")
  }

  $states = New-RustGuardOrdinalDictionary
  $stack = New-Object System.Collections.Generic.List[string]
  $postorder = New-Object System.Collections.Generic.List[string]
  $cycles = New-Object System.Collections.Generic.List[string]
  foreach ($id in (Get-RustGuardOrdinalSortedStrings -Values ([string[]]@($Graph.Nodes.Keys)))) {
    if (-not $states.ContainsKey($id)) {
      Visit-LayerDependencyNode $Graph $id $states $stack $postorder $cycles
    }
  }
  foreach ($cycle in $cycles) { $violations.Add($cycle) }
  $longest = [string[]]@()
  if ($cycles.Count -eq 0) {
    $paths = New-RustGuardOrdinalDictionary
    foreach ($id in $postorder) {
      $bestTail = [string[]]@()
      foreach ($next in (Get-RustGuardOrdinalSortedStrings -Values ([string[]]@($Graph.Nodes[$id].Forward.Keys)))) {
        $candidate = [string[]]@($paths[$next])
        if ($candidate.Count -gt $bestTail.Count) { $bestTail = $candidate }
      }
      $paths.Add($id, ([string[]]@($id) + $bestTail))
    }
    foreach ($id in (Get-RustGuardOrdinalSortedStrings -Values ([string[]]@($Graph.Nodes.Keys)))) {
      $candidate = [string[]]@($paths[$id])
      if ($candidate.Count -gt $longest.Count) { $longest = $candidate }
    }
    if ($longest.Count -gt 10) {
      $violations.Add("[dependency-depth] longest production workspace path has $($longest.Count) nodes; limit=10:`n  $(Format-LayerPath $Graph $longest)")
    }
  }
  return [PSCustomObject]@{
    Violations=$violations.ToArray(); DesktopFanout=$desktopFanout
    LongestPath=$longest; LongestNodeCount=$(if ($cycles.Count -eq 0) { $longest.Count } else { $null })
    CycleCount=$cycles.Count
  }
}

function New-LayerSelfTestMetadata {
  param([string[]]$ExtraNames = @())
  $names = @(
    'forensics-desktop', 'app-services', 'transport', 'domain', 'mcp-adapter',
    'portable-updater', 'infrastructure', 'evidence-mount', 'physical-mount',
    'evidence-emulation', 'emulation-services', 'evidence-access', 'evidence-block',
    'source-kernel', 'ceph-reconstruction', 'evidence-core', 'fs-ntfs', 'fs-lvm',
    'image-e01', 'image-access', 'import-core', 'structure-runtime', 'source-reconstruction',
    'persistence-source', 'persistence-sqlite', 'artifacts-windows', 'evtx'
  ) + $ExtraNames
  $packages = @(
    foreach ($name in $names) {
      $relative = if ($name -ceq 'forensics-desktop') { 'apps/desktop/src-tauri/Cargo.toml' } elseif ($name -ceq 'evtx') {
        'crates/evtx-patched/Cargo.toml'
      } else { "crates/$name/Cargo.toml" }
      [PSCustomObject]@{
        id="fixture:$name@0.1.1"; name=$name; manifest_path=(Join-Path $repoRoot $relative); dependencies=@()
      }
    }
  )
  $metadata = [PSCustomObject]@{ workspace_root=$repoRoot; workspace_members=@($packages | ForEach-Object { $_.id }); packages=$packages }
  foreach ($name in $script:LayerDesktopNames) { Add-LayerSelfTestDependency $metadata 'forensics-desktop' $name }
  Add-LayerSelfTestDependency $metadata 'mcp-adapter' 'app-services'
  Add-LayerSelfTestDependency $metadata 'app-services' 'evidence-access'
  Add-LayerSelfTestDependency $metadata 'evidence-access' 'ceph-reconstruction'
  Add-LayerSelfTestDependency $metadata 'ceph-reconstruction' 'source-kernel'
  Add-LayerSelfTestDependency $metadata 'source-kernel' 'persistence-source'
  Add-LayerSelfTestDependency $metadata 'persistence-source' 'persistence-sqlite'
  Add-LayerSelfTestDependency $metadata 'persistence-sqlite' 'domain'
  Add-LayerSelfTestDependency $metadata 'evidence-access' 'image-access'
  Add-LayerSelfTestDependency $metadata 'image-access' 'fs-lvm'
  Add-LayerSelfTestDependency $metadata 'image-access' 'image-e01'
  Add-LayerSelfTestDependency $metadata 'fs-lvm' 'evidence-core'
  Add-LayerSelfTestDependency $metadata 'evidence-core' 'domain'
  Add-LayerSelfTestDependency $metadata 'evidence-block' 'image-e01'
  return $metadata
}

function Get-LayerSelfTestPackage {
  param($Metadata, [string]$Name)
  $packages = @($Metadata.packages | Where-Object { $_.name -ceq $Name })
  if ($packages.Count -ne 1) { throw "Self-test package lookup failed: $Name" }
  return $packages[0]
}

function Add-LayerSelfTestDependency {
  param($Metadata, [string]$From, [string]$To, $Kind = $null, $Alias = $null, $Target = $null, [bool]$Optional = $false)
  $source = Get-LayerSelfTestPackage $Metadata $From
  $destination = Get-LayerSelfTestPackage $Metadata $To
  $source.dependencies += [PSCustomObject]@{
    name=$destination.name; rename=$Alias; kind=$Kind; target=$Target; optional=$Optional; source=$null
    path=[System.IO.Path]::GetDirectoryName($destination.manifest_path)
  }
}

function Assert-LayerSelfTestCase {
  param($Metadata, [string]$Label, [string[]]$ExpectedCodes = @(), [string[]]$ExpectedText = @(), [int]$Fanout = -1, [int]$Depth = -1)
  $graph = Get-LayerDependencyGraph -Metadata $Metadata
  $result = Get-LayerFanoutEvaluation -Graph $graph
  $text = $result.Violations -join "`n"
  $actualCodes = @(
    foreach ($violation in $result.Violations) {
      if ($violation -notmatch '^\[([^\]]+)\]') { throw "Self-test invalid diagnostic: $Label" }
      $Matches[1]
    }
  )
  $actualCodes = @(Get-RustGuardOrdinalSortedStrings -Values ([string[]]@($actualCodes | Select-Object -Unique)))
  $expected = @(Get-RustGuardOrdinalSortedStrings -Values ([string[]]@($ExpectedCodes | Select-Object -Unique)))
  if (($actualCodes -join ',') -cne ($expected -join ',')) {
    throw "Layer self-test '$Label': expected [$($expected -join ',')], got [$($actualCodes -join ',')]. $text"
  }
  foreach ($fragment in $ExpectedText) {
    if (-not $text.Contains($fragment)) { throw "Layer self-test '$Label': missing diagnostic fragment '$fragment'. $text" }
  }
  if ($Fanout -ge 0 -and $result.DesktopFanout -ne $Fanout) { throw "Layer self-test '$Label': wrong fanout" }
  if ($Depth -ge 0 -and $result.LongestNodeCount -ne $Depth) { throw "Layer self-test '$Label': wrong node depth" }
  $script:LayerSelfTestChecks++
  return [PSCustomObject]@{ Graph=$graph; Result=$result }
}

function Assert-LayerSelfTestMalformed {
  param($Metadata, [string]$Label, [string]$ExpectedText)
  $rejected = $false
  try { [void](Get-LayerDependencyGraph -Metadata $Metadata) } catch {
    if (-not $_.Exception.Message.Contains($ExpectedText)) { throw "Layer self-test '$Label': unexpected error: $($_.Exception.Message)" }
    $rejected = $true
  }
  if (-not $rejected) { throw "Layer self-test '$Label': malformed graph was accepted" }
  $script:LayerSelfTestChecks++
}

function Invoke-LayerFanoutSelfTest {
  $script:LayerSelfTestChecks = 0
  $m = New-LayerSelfTestMetadata
  [void](Assert-LayerSelfTestCase $m 'approved destinations and format edges' -Fanout 10 -Depth 9)

  # Deduplicate package edges, retain all normal/build/cfg/alias declarations.
  Add-LayerSelfTestDependency $m 'forensics-desktop' 'app-services' -Alias 'service-alias' -Target 'cfg(windows)'
  Add-LayerSelfTestDependency $m 'forensics-desktop' 'app-services' -Alias 'service-alias' -Target 'cfg(unix)' -Optional $true
  Add-LayerSelfTestDependency $m 'forensics-desktop' 'app-services' -Kind 'build' -Alias 'build-service'
  Add-LayerSelfTestDependency $m 'forensics-desktop' 'app-services' -Kind 'build' -Alias 'build-service'
  $case = Assert-LayerSelfTestCase $m 'duplicate targets/build edges count once' -Fanout 10 -Depth 9
  $desktop = Get-LayerSelfTestPackage $m 'forensics-desktop'
  $app = Get-LayerSelfTestPackage $m 'app-services'
  if ($case.Graph.Nodes[$desktop.id].Forward[$app.id].Declarations.Count -ne 4) { throw 'Declaration diagnostics were lost or duplicated' }

  $m = New-LayerSelfTestMetadata @('rogue')
  Add-LayerSelfTestDependency $m 'forensics-desktop' 'rogue' -Kind 'dev'
  Add-LayerSelfTestDependency $m 'app-services' 'fs-ntfs' -Kind 'dev' -Alias 'test-driver'
  Add-LayerSelfTestDependency $m 'domain' 'forensics-desktop' -Kind 'dev'
  Add-LayerSelfTestDependency $m 'forensics-desktop' 'app-services' -Kind 'dev'
  [void](Assert-LayerSelfTestCase $m 'dev-only fanout/bypass/cycle excluded' -Fanout 10 -Depth 9)

  foreach ($kind in @($null, 'build')) {
    $m = New-LayerSelfTestMetadata @('rogue')
    Add-LayerSelfTestDependency $m 'forensics-desktop' 'rogue' -Kind $kind -Alias 'looks-approved' -Target 'cfg(windows)'
    [void](Assert-LayerSelfTestCase $m 'eleventh desktop destination' @('desktop-fanout', 'desktop-allowlist') @(
      '11 distinct', 'alias=looks-approved', 'target=cfg(windows)', 'fixture:rogue@0.1.1', 'manifest=crates/rogue/Cargo.toml'
    ) -Fanout 11)
  }

  foreach ($upper in $script:LayerUpperServices) {
    $m = New-LayerSelfTestMetadata
    Add-LayerSelfTestDependency $m $upper 'fs-ntfs' -Alias 'harmless-domain' -Target 'cfg(unix)'
    [void](Assert-LayerSelfTestCase $m "specified upper service $upper" @('service-boundary') @(
      "$upper [id=", 'fs-ntfs [id=', 'alias=harmless-domain', 'target=cfg(unix)', 'specified upper service'
    ))
  }
  $m = New-LayerSelfTestMetadata
  Add-LayerSelfTestDependency $m 'app-services' 'image-e01' -Kind 'build' -Alias 'build-image' -Optional $true
  [void](Assert-LayerSelfTestCase $m 'build/optional boundary bypass' @('service-boundary') @('kind=build', 'alias=build-image', 'optional=True'))
  $m = New-LayerSelfTestMetadata
  $desktop = Get-LayerSelfTestPackage $m 'forensics-desktop'
  $desktop.dependencies = @()
  Add-LayerSelfTestDependency $m 'forensics-desktop' 'import-core'
  [void](Assert-LayerSelfTestCase $m 'below-cap desktop still needs allowlist' @('desktop-allowlist') -Fanout 1)

  $m = New-LayerSelfTestMetadata
  $app = Get-LayerSelfTestPackage $m 'app-services'
  $app.manifest_path = Join-Path $repoRoot 'tools/app-services/Cargo.toml'
  foreach ($source in @('forensics-desktop', 'mcp-adapter')) {
    foreach ($dependency in (Get-LayerSelfTestPackage $m $source).dependencies) {
      if ($dependency.name -ceq 'app-services') { $dependency.path = Split-Path -Parent $app.manifest_path }
    }
  }
  [void](Assert-LayerSelfTestCase $m 'desktop allowlist checks package path as well as name' @('desktop-allowlist') @('tools/app-services/Cargo.toml') -Fanout 10)

  foreach ($owner in $script:LayerBoundaryOwners) {
    $m = New-LayerSelfTestMetadata
    Add-LayerSelfTestDependency $m $owner 'fs-ntfs' -Alias 'approved-driver'
    [void](Assert-LayerSelfTestCase $m "exact boundary owner $owner")
  }
  $m = New-LayerSelfTestMetadata
  $owner = Get-LayerSelfTestPackage $m 'evidence-access'
  $owner.manifest_path = Join-Path $repoRoot 'tools/evidence-access/Cargo.toml'
  # Update its inbound path so only owner identity, not metadata consistency, fails.
  (Get-LayerSelfTestPackage $m 'app-services').dependencies[0].path = Split-Path -Parent $owner.manifest_path
  Add-LayerSelfTestDependency $m 'evidence-access' 'fs-ntfs'
  [void](Assert-LayerSelfTestCase $m 'same owner name at unapproved path' @('service-boundary') @('tools/evidence-access/Cargo.toml', 'confirm this exact package pair'))

  $m = New-LayerSelfTestMetadata
  Add-LayerSelfTestDependency $m 'image-access' 'fs-ntfs'
  [void](Assert-LayerSelfTestCase $m 'image adapter cannot acquire unrelated drivers' @('service-boundary') @('image-access [id=', 'fs-ntfs [id='))
  foreach ($source in @('fs-ntfs', 'artifacts-windows', 'evtx', 'source-kernel')) {
    $m = New-LayerSelfTestMetadata
    Add-LayerSelfTestDependency $m $source 'image-e01'
    [void](Assert-LayerSelfTestCase $m "no blanket parser/driver/vendor exemption: $source" @('service-boundary') @(
      "$source [id=", 'confirm this exact package pair'
    ))
  }
  $m = New-LayerSelfTestMetadata @('fs-future')
  Add-LayerSelfTestDependency $m 'app-services' 'fs-future'
  [void](Assert-LayerSelfTestCase $m 'new low-level destination is covered' @('service-boundary') @('fs-future [id='))

  $m = New-LayerSelfTestMetadata
  # Same names, but no member path: neither becomes an internal graph edge.
  (Get-LayerSelfTestPackage $m 'app-services').dependencies += [PSCustomObject]@{
    name='fs-ntfs'; rename='registry-driver'; kind=$null; target=$null; optional=$false
    source='registry+https://example.invalid/index'
  }
  $external = [PSCustomObject]@{
    id='nonmember:image-e01@2'; name='image-e01'
    manifest_path=(Join-Path $repoRoot 'vendor/nonmember-image/Cargo.toml'); dependencies=@()
  }
  $m.packages += $external
  (Get-LayerSelfTestPackage $m 'app-services').dependencies += [PSCustomObject]@{
    name='image-e01'; rename='nonmember-driver'; kind=$null; target=$null; optional=$false; source=$null
    path=(Split-Path -Parent $external.manifest_path)
  }
  [void](Assert-LayerSelfTestCase $m 'only workspace identities count' -Fanout 10 -Depth 9)

  foreach ($size in @(10, 11)) {
    $chain = @(1..$size | ForEach-Object { "chain-$_" })
    $m = New-LayerSelfTestMetadata $chain
    for ($i = 0; $i -lt $size - 1; $i++) {
      Add-LayerSelfTestDependency $m $chain[$i] $chain[$i + 1] -Kind 'build' -Alias "hop-$i" -Target 'cfg(windows)'
    }
    if ($size -eq 10) {
      [void](Assert-LayerSelfTestCase $m 'ten nodes accepted including build edges' -Depth 10)
    } else {
      $fragments = @('11 nodes', 'kind=build', 'alias=hop-9', 'target=cfg(windows)')
      foreach ($name in $chain) { $fragments += "$name [id=" }
      [void](Assert-LayerSelfTestCase $m 'disconnected eleven-node path rejected' @('dependency-depth') $fragments -Depth 11)
    }
  }

  $m = New-LayerSelfTestMetadata @('cycle-a', 'cycle-b', 'cycle-c')
  Add-LayerSelfTestDependency $m 'cycle-a' 'cycle-b' -Alias 'first-hop'
  Add-LayerSelfTestDependency $m 'cycle-b' 'cycle-c' -Kind 'build' -Alias 'second-hop'
  Add-LayerSelfTestDependency $m 'cycle-c' 'cycle-a' -Alias 'back-hop'
  $case = Assert-LayerSelfTestCase $m 'cycle reports every edge' @('graph-cycle') @(
    'alias=first-hop', 'alias=second-hop', 'alias=back-hop', 'kind=build', 'cycle-a -> cycle-b -> cycle-c -> cycle-a'
  )
  if ($null -ne $case.Result.LongestNodeCount) { throw 'Cyclic graph falsely reported a longest path' }
  $m = New-LayerSelfTestMetadata @('self-cycle')
  Add-LayerSelfTestDependency $m 'self-cycle' 'self-cycle'
  [void](Assert-LayerSelfTestCase $m 'self cycle' @('graph-cycle') @('self-cycle -> self-cycle'))

  $m = New-LayerSelfTestMetadata
  $m.workspace_members += 'missing-id'
  Assert-LayerSelfTestMalformed $m 'missing member record' 'workspace member has no package record'
  $m = New-LayerSelfTestMetadata
  $m.packages += $m.packages[0]
  Assert-LayerSelfTestMalformed $m 'duplicate package ID' 'duplicate package id'
  $m = New-LayerSelfTestMetadata
  $m.workspace_members += $m.workspace_members[0]
  Assert-LayerSelfTestMalformed $m 'duplicate member ID' 'duplicate workspace member'
  $m = New-LayerSelfTestMetadata
  $m.packages[1].manifest_path = $m.packages[0].manifest_path
  Assert-LayerSelfTestMalformed $m 'duplicate destination root' 'duplicate workspace package root'
  $m = New-LayerSelfTestMetadata
  (Get-LayerSelfTestPackage $m 'app-services').dependencies[0].name = 'domain'
  Assert-LayerSelfTestMalformed $m 'dependency name/path disagreement' 'dependency package identity mismatch'
  $m = New-LayerSelfTestMetadata
  (Get-LayerSelfTestPackage $m 'app-services').PSObject.Properties.Remove('dependencies')
  Assert-LayerSelfTestMalformed $m 'missing dependencies' 'missing dependencies'
  $m = New-LayerSelfTestMetadata
  (Get-LayerSelfTestPackage $m 'app-services').dependencies[0].kind = 'future-kind'
  Assert-LayerSelfTestMalformed $m 'unknown dependency kind' 'unsupported dependency kind'
  $m = New-LayerSelfTestMetadata
  (Get-LayerSelfTestPackage $m 'app-services').dependencies[0].path = '../evidence-access'
  Assert-LayerSelfTestMalformed $m 'relative dependency path' 'non-absolute dependency path'
  $m = New-LayerSelfTestMetadata
  (Get-LayerSelfTestPackage $m 'app-services').dependencies[0].source = 'registry+https://example.invalid/index'
  Assert-LayerSelfTestMalformed $m 'path/source disagreement' 'dependency package identity mismatch'
  $m = New-LayerSelfTestMetadata
  $m.workspace_root = Join-Path $repoRoot 'other-root'
  Assert-LayerSelfTestMalformed $m 'wrong workspace root' 'workspace_root does not match'
  $m = New-LayerSelfTestMetadata
  $m.workspace_members = @()
  Assert-LayerSelfTestMalformed $m 'empty workspace' 'workspace_members/packages must not be null or empty'
  $m = New-LayerSelfTestMetadata
  (Get-LayerSelfTestPackage $m 'forensics-desktop').manifest_path = Join-Path $repoRoot 'tools/desktop/Cargo.toml'
  [void](Assert-LayerSelfTestCase $m 'desktop cannot move silently' @('desktop-identity'))

  Write-Host "Layer fanout self-tests passed: $script:LayerSelfTestChecks in-memory graph cases; no Cargo process or filesystem fixture was used."
}

# Dot-sourcing exposes the pure graph/policy functions without a scan or Cargo.
if ($MyInvocation.InvocationName -eq '.') { return }
if ($SelfTest) { Invoke-LayerFanoutSelfTest; return }

$metadata = Invoke-RustGuardCargoMetadata -RepoRoot $repoRoot
$graph = Get-LayerDependencyGraph -Metadata $metadata -Root $repoRoot
Assert-LayerWorkspaceFiles -Graph $graph
$result = Get-LayerFanoutEvaluation -Graph $graph
if ($result.Violations.Count -gt 0) {
  throw ("Layer fanout guard failed:`n- " + ($result.Violations -join "`n- "))
}
Write-Host "Layer fanout guard passed: $($graph.Nodes.Count) workspace identities, $($graph.Edges.Count) normal/build package edges, desktop fanout=$($result.DesktopFanout)/10, longest path=$($result.LongestNodeCount)/10 nodes."
