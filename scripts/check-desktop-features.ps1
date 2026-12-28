[CmdletBinding()]
param()

$ErrorActionPreference = 'Stop'
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    $groups = @{
        mount = @('mount-services', 'physical-mount', 'evidence-mount')
        emulation = @('emulation-services', 'evidence-emulation')
        mcp = @('mcp-adapter', 'rmcp')
        android = @('artifacts-android', 'image-android', 'android-abx')
    }
    foreach ($edition in 'core', 'mount', 'emulation', 'mcp', 'android', 'mount,emulation,mcp', 'full', 'default') {
        $options = @('-p', 'forensics-desktop', '--locked', '--target', 'x86_64-pc-windows-msvc')
        if ($edition -ne 'default') { $options += '--no-default-features' }
        if ($edition -notin 'core', 'default') { $options += @('--features', $edition) }
        $packages = cargo tree @options --prefix none --edges normal,build --format '{p}'
        if ($LASTEXITCODE -ne 0) { throw "Could not resolve $edition dependencies" }
        $names = $packages | ForEach-Object { ($_ -split ' ', 2)[0] }
        foreach ($group in $groups.Keys) {
            $enabled = $edition -in 'default', 'full' -or $group -in $edition.Split(',')
            foreach ($package in $groups[$group]) {
                if (($package -in $names) -ne $enabled) {
                    throw "$edition has incorrect dependency selection for $package"
                }
            }
        }
        $needsDriver = $edition -in 'default', 'full' -or 'mount' -in $edition.Split(',') -or 'emulation' -in $edition.Split(',')
        foreach ($package in 'dokan-adapter', 'dokan', 'dokan-sys') {
            if (($package -in $names) -ne $needsDriver) {
                throw "$edition has incorrect dependency selection for $package"
            }
        }
        Write-Host "Verified $edition desktop dependencies"
    }
} finally {
    Pop-Location
}
