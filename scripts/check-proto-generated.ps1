# Requires -Version 5.1
param()

& (Join-Path $PSScriptRoot 'generate-proto.ps1') -Check
