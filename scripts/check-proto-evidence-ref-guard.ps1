<#
.SYNOPSIS
  CI guard: enforce single-authority EvidenceRef across Protobuf schemas.
.DESCRIPTION
  Scans all proto/**/*.proto definitions and verifies:
  1. Request messages (*Request) do not declare a bare file_id field.
  2. No Protobuf message mixes a bare file_id field with an EvidenceRef field.
  Block/line comments, string literals, reserved statements, and field options
  are ignored so reserved "file_id"; declarations remain allowed.
#>
param(
    [switch]$SelfTest
)

$ErrorActionPreference = 'Stop'

function Remove-ProtoComments {
    param([string]$Text)

    $sb = New-Object System.Text.StringBuilder
    $len = $Text.Length
    $i = 0
    $inDouble = $false
    $inSingle = $false

    while ($i -lt $len) {
        $ch = $Text[$i]
        $next = if ($i + 1 -lt $len) { $Text[$i + 1] } else { [char]0 }

        if ($inDouble) {
            [void]$sb.Append($ch)
            if ($ch -eq '\' -and $i + 1 -lt $len) {
                $i++
                [void]$sb.Append($Text[$i])
            } elseif ($ch -eq '"') {
                $inDouble = $false
            }
            $i++
            continue
        }

        if ($inSingle) {
            [void]$sb.Append($ch)
            if ($ch -eq '\' -and $i + 1 -lt $len) {
                $i++
                [void]$sb.Append($Text[$i])
            } elseif ($ch -eq "'") {
                $inSingle = $false
            }
            $i++
            continue
        }

        if ($ch -eq '"' ) {
            $inDouble = $true
            [void]$sb.Append($ch)
            $i++
            continue
        }
        if ($ch -eq "'") {
            $inSingle = $true
            [void]$sb.Append($ch)
            $i++
            continue
        }
        if ($ch -eq '/' -and $next -eq '/') {
            while ($i -lt $len -and $Text[$i] -ne "`n" -and $Text[$i] -ne "`r") {
                $i++
            }
            continue
        }
        if ($ch -eq '/' -and $next -eq '*') {
            $i += 2
            while ($i + 1 -lt $len -and -not ($Text[$i] -eq '*' -and $Text[$i + 1] -eq '/')) {
                if ($Text[$i] -eq "`n") {
                    [void]$sb.Append("`n")
                }
                $i++
            }
            $i += 2
            [void]$sb.Append(' ')
            continue
        }

        [void]$sb.Append($ch)
        $i++
    }

    return $sb.ToString()
}

function Find-EnclosingMessageFrame {
    param([System.Collections.Generic.List[hashtable]]$Stack)

    for ($idx = $Stack.Count - 1; $idx -ge 0; $idx--) {
        $frame = $Stack[$idx]
        if ($frame.Kind -eq 'oneof') {
            continue
        }
        if ($frame.Kind -eq 'message') {
            return $frame
        }
        return $null
    }
    return $null
}

function Test-ProtoEvidenceRefContent {
    param(
        [string]$Content,
        [string]$SourceLabel = '<memory>'
    )

    $stripped = Remove-ProtoComments -Text $Content
    $violations = New-Object System.Collections.Generic.List[string]
    $stack = New-Object System.Collections.Generic.List[hashtable]
    $stmt = New-Object System.Text.StringBuilder
    $inDouble = $false
    $inSingle = $false
    $bracketDepth = 0

    for ($i = 0; $i -lt $stripped.Length; $i++) {
        $ch = $stripped[$i]

        if ($inDouble) {
            if ($bracketDepth -eq 0) {
                [void]$stmt.Append($ch)
            }
            if ($ch -eq '\' -and $i + 1 -lt $stripped.Length) {
                $i++
                if ($bracketDepth -eq 0) {
                    [void]$stmt.Append($stripped[$i])
                }
            } elseif ($ch -eq '"') {
                $inDouble = $false
            }
            continue
        }

        if ($inSingle) {
            if ($bracketDepth -eq 0) {
                [void]$stmt.Append($ch)
            }
            if ($ch -eq '\' -and $i + 1 -lt $stripped.Length) {
                $i++
                if ($bracketDepth -eq 0) {
                    [void]$stmt.Append($stripped[$i])
                }
            } elseif ($ch -eq "'") {
                $inSingle = $false
            }
            continue
        }

        if ($ch -eq '"') {
            $inDouble = $true
            if ($bracketDepth -eq 0) {
                [void]$stmt.Append($ch)
            }
            continue
        }
        if ($ch -eq "'") {
            $inSingle = $true
            if ($bracketDepth -eq 0) {
                [void]$stmt.Append($ch)
            }
            continue
        }

        if ($ch -eq '[') {
            $bracketDepth++
            continue
        }
        if ($ch -eq ']' -and $bracketDepth -gt 0) {
            $bracketDepth--
            continue
        }
        if ($bracketDepth -gt 0) {
            continue
        }

        if ($ch -eq '{') {
            $header = $stmt.ToString().Trim()
            $stmt.Length = 0
            if ($header -match '^\s*message\s+([A-Za-z_][A-Za-z0-9_]*)\s*$') {
                $name = $Matches[1]
                $parentMsg = Find-EnclosingMessageFrame -Stack $stack
                $fullName = if ($null -ne $parentMsg) { "$($parentMsg.FullName).$name" } else { $name }
                $stack.Add(@{
                    Kind = 'message'
                    Name = $name
                    FullName = $fullName
                    HasFileId = $false
                    HasEvidenceRef = $false
                })
            } elseif ($header -match '^\s*oneof\s+[A-Za-z_][A-Za-z0-9_]*\s*$') {
                $stack.Add(@{
                    Kind = 'oneof'
                })
            } else {
                $stack.Add(@{
                    Kind = 'ignore'
                })
            }
            continue
        }

        if ($ch -eq '}') {
            $stmt.Length = 0
            if ($stack.Count -gt 0) {
                $top = $stack[$stack.Count - 1]
                $stack.RemoveAt($stack.Count - 1)
                if ($top.Kind -eq 'message') {
                    if ($top.Name.EndsWith('Request') -and $top.HasFileId) {
                        $violations.Add("$SourceLabel`: $($top.FullName) declares bare file_id in a Request message")
                    }
                    if ($top.HasFileId -and $top.HasEvidenceRef) {
                        $violations.Add("$SourceLabel`: $($top.FullName) mixes bare file_id with EvidenceRef")
                    }
                }
            }
            continue
        }

        if ($ch -eq ';') {
            $decl = ($stmt.ToString() -replace '\s+', ' ').Trim()
            $stmt.Length = 0
            if ([string]::IsNullOrWhiteSpace($decl)) {
                continue
            }
            $frame = Find-EnclosingMessageFrame -Stack $stack
            if ($null -eq $frame) {
                continue
            }
            if ($decl -match '^(?:reserved|option|extensions|extend|syntax|package|import)\b') {
                continue
            }
            if ($decl -match '(?:^|[^A-Za-z0-9_])file_id\s*=') {
                $frame.HasFileId = $true
            }
            if ($decl -match '(?:^|[\s.])EvidenceRef\s+[A-Za-z_][A-Za-z0-9_]*\s*=') {
                $frame.HasEvidenceRef = $true
            }
            continue
        }

        [void]$stmt.Append($ch)
    }

    return ,$violations.ToArray()
}

function Invoke-SelfTest {
    $passing = @(
        @{
            Name = 'request using reserved file_id and EvidenceRef'
            Proto = @'
syntax = "proto3";
package test.v1;
message GetFileMetadataRequest {
  reserved 2;
  reserved "file_id";
  meow.evidence.v1.EvidenceRef file_ref = 1;
}
'@
        },
        @{
            Name = 'oneof using reserved file_id and EvidenceRef'
            Proto = @'
syntax = "proto3";
package test.v1;
message ReadFileRequest {
  reserved 1;
  reserved "file_id";
  oneof target {
    meow.evidence.v1.EvidenceRef file_ref = 7;
    string handle_id = 2;
  }
}
'@
        },
        @{
            Name = 'unmigrated DTO with file_id only and no EvidenceRef'
            Proto = @'
syntax = "proto3";
package test.v1;
message EmailRecordDto {
  string artifact_id = 1;
  string file_id = 2;
}
'@
        },
        @{
            Name = 'parent_file_id and source_file_id alongside EvidenceRef'
            Proto = @'
syntax = "proto3";
package test.v1;
message LineageNode {
  optional string parent_file_id = 1;
  optional string source_file_id = 2;
  meow.evidence.v1.EvidenceRef evidence_ref = 3;
}
'@
        },
        @{
            Name = 'nested message isolation'
            Proto = @'
syntax = "proto3";
package test.v1;
message OuterMessage {
  meow.evidence.v1.EvidenceRef evidence_ref = 1;
  message InnerDto {
    string file_id = 1;
  }
}
'@
        }
    )

    foreach ($case in $passing) {
        $result = Test-ProtoEvidenceRefContent -Content $case.Proto -SourceLabel $case.Name
        if ($result.Count -ne 0) {
            throw ("SelfTest expected PASS for '$($case.Name)' but got violations: " + ($result -join '; '))
        }
    }

    $failing = @(
        @{
            Name = 'request with bare file_id'
            Proto = @'
syntax = "proto3";
package test.v1;
message GetFileMetadataRequest {
  string file_id = 1;
}
'@
        },
        @{
            Name = 'dual-track message with file_id and EvidenceRef'
            Proto = @'
syntax = "proto3";
package test.v1;
message SearchFileHit {
  string file_id = 1;
  meow.evidence.v1.EvidenceRef evidence_ref = 2;
}
'@
        },
        @{
            Name = 'dual-track via oneof inside message'
            Proto = @'
syntax = "proto3";
package test.v1;
message DualOneofResponse {
  string file_id = 1;
  oneof target {
    meow.evidence.v1.EvidenceRef file_ref = 2;
  }
}
'@
        },
        @{
            Name = 'request nested inside service with bare file_id in oneof'
            Proto = @'
syntax = "proto3";
package test.v1;
message Outer {
  message ReadItemRequest {
    oneof target {
      string file_id = 1;
    }
  }
}
'@
        }
    )

    foreach ($case in $failing) {
        $result = Test-ProtoEvidenceRefContent -Content $case.Proto -SourceLabel $case.Name
        if ($result.Count -eq 0) {
            throw "SelfTest expected FAILURE for '$($case.Name)' but no violations were reported"
        }
    }

    Write-Host "OK: check-proto-evidence-ref-guard.ps1 self-test passed ($($passing.Count) pass, $($failing.Count) fail fixtures)."
}

if ($SelfTest) {
    Invoke-SelfTest
    exit 0
}

$repoRoot = Split-Path -Parent $PSScriptRoot
$protoRoot = Join-Path $repoRoot 'proto'
if (-not (Test-Path -LiteralPath $protoRoot)) {
    throw "Proto directory not found: $protoRoot"
}

$allViolations = New-Object System.Collections.Generic.List[string]
$protoFiles = Get-ChildItem -Path $protoRoot -Filter '*.proto' -Recurse -File | Sort-Object FullName

foreach ($file in $protoFiles) {
    $relative = $file.FullName.Substring($repoRoot.Length + 1) -replace '\\', '/'
    $content = Get-Content -LiteralPath $file.FullName -Raw -Encoding UTF8
    $violations = Test-ProtoEvidenceRefContent -Content $content -SourceLabel $relative
    foreach ($v in $violations) {
        $allViolations.Add($v)
    }
}

if ($allViolations.Count -gt 0) {
    Write-Host "ERROR: Proto EvidenceRef authority violations detected:" -ForegroundColor Red
    foreach ($v in $allViolations) {
        Write-Host "  $v"
    }
    exit 1
}

Write-Host "OK: checked $($protoFiles.Count) proto files; no Request file_id or dual file_id+EvidenceRef violations."
