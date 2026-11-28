param([string]$MakeNsis)
$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path $PSScriptRoot -Parent
$release = Join-Path $projectRoot 'release'
$cargoExecutable = Join-Path $env:USERPROFILE '.cargo/bin/cargo.exe'
& (Join-Path $PSScriptRoot 'build.ps1') -Action build -Release

$staging = Join-Path $release ('package-' + [Guid]::NewGuid().ToString('N'))
$portable = Join-Path $staging 'PixelFerry'
New-Item -ItemType Directory -Force -Path $portable | Out-Null
try {
    Copy-Item -LiteralPath (Join-Path $projectRoot 'target/release/pixelferry.exe'),
        (Join-Path $projectRoot 'target/release/pixelferry-agent-bridge.exe'),
        (Join-Path $projectRoot 'resources/THIRD_PARTY.md'),
        (Join-Path $projectRoot 'README.md'), (Join-Path $projectRoot 'Cargo.lock'),
        (Join-Path $projectRoot 'LICENSE') -Destination $portable
    Copy-Item -LiteralPath (Join-Path $projectRoot 'resources/tools'), (Join-Path $projectRoot 'docs') -Destination $portable -Recurse
    foreach ($runtimeName in @('vcruntime140.dll','vcruntime140_1.dll','msvcp140.dll','msvcp140_1.dll','msvcp140_2.dll','msvcp140_atomic_wait.dll')) {
        $runtimeSource = Join-Path $env:WINDIR "System32/$runtimeName"
        if (!(Test-Path -LiteralPath $runtimeSource)) { throw "Missing app-local Microsoft runtime: $runtimeName" }
        Copy-Item -LiteralPath $runtimeSource -Destination $portable
    }

    $licenseDirectory = Join-Path $portable 'licenses'
    New-Item -ItemType Directory -Path $licenseDirectory | Out-Null
    $metadata = & $cargoExecutable metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc --manifest-path (Join-Path $projectRoot 'Cargo.toml')
    if ($LASTEXITCODE -ne 0) { throw 'Could not resolve dependency notices.' }
    $workspace = $metadata | ConvertFrom-Json
    $nodes = @{}
    foreach ($node in $workspace.resolve.nodes) { $nodes[$node.id] = $node }
    $pending = New-Object 'System.Collections.Generic.Queue[string]'
    foreach ($package in $workspace.packages | Where-Object { !$_.source }) { $pending.Enqueue($package.id) }
    $distributable = New-Object 'System.Collections.Generic.HashSet[string]'
    while ($pending.Count -gt 0) {
        $id = $pending.Dequeue()
        if (!$distributable.Add($id)) { continue }
        foreach ($dependency in $nodes[$id].deps) {
            if ($dependency.dep_kinds | Where-Object { $_.kind -ne 'dev' }) { $pending.Enqueue($dependency.pkg) }
        }
    }
    foreach ($package in $workspace.packages | Where-Object { $_.source -and $distributable.Contains($_.id) }) {
        $source = Split-Path -Parent $package.manifest_path
        $notices = @(Get-ChildItem -LiteralPath $source -File | Where-Object Name -Match '^(LICEN[CS]E|COPYING|NOTICE|UNLICENSE)')
        if ($notices.Count -eq 0) { continue }
        $destination = Join-Path $licenseDirectory ($package.name + '-' + $package.version)
        New-Item -ItemType Directory -Path $destination | Out-Null
        Copy-Item -LiteralPath $notices.FullName -Destination $destination
    }
    $skiaNotices = Get-ChildItem (Join-Path $projectRoot 'target/release/build/skia-bindings-*/out/skia/LICENSE*')
    foreach ($notice in $skiaNotices | Select-Object -First 1) {
        Copy-Item -LiteralPath $notice.FullName -Destination (Join-Path $portable 'Skia-LICENSE.txt')
    }

    # ZIP timestamps are restricted to 1980–2107. Normalize only staged copies.
    $zipMinimum = [datetime]::new(1980, 1, 1, 0, 0, 0)
    $zipMaximum = [datetime]::new(2107, 12, 31, 23, 59, 58)
    foreach ($item in (Get-ChildItem -LiteralPath $portable -Recurse -Force)) {
        if ($item.LastWriteTime -lt $zipMinimum) { $item.LastWriteTime = $zipMinimum }
        elseif ($item.LastWriteTime -gt $zipMaximum) { $item.LastWriteTime = $zipMaximum }
    }
    $zip = Join-Path $release 'PixelFerry-0.2.0-win-x64.zip'
    $installer = Join-Path $release 'PixelFerry-Setup-0.2.0.exe'
    Compress-Archive -LiteralPath $portable -DestinationPath $zip -Force

    if (!$MakeNsis) { $MakeNsis = (Get-Command makensis.exe -ErrorAction SilentlyContinue).Source }
    if (!$MakeNsis) {
        $MakeNsis = Get-ChildItem (Join-Path $projectRoot '.tools/nsis') -Recurse -Filter makensis.exe -ErrorAction SilentlyContinue |
            Select-Object -First 1 -ExpandProperty FullName
    }
    if (!$MakeNsis) { throw 'Portable ZIP created; supply -MakeNsis path to build installer.' }
    & $MakeNsis "/DPROJECT_ROOT=$projectRoot" "/DPORTABLE_ROOT=$portable" (Join-Path $PSScriptRoot 'installer.nsi')
    if ($LASTEXITCODE -ne 0) { throw 'NSIS packaging failed.' }
    Get-FileHash -Algorithm SHA256 $zip, $installer | Format-Table
} finally {
    $resolvedStaging = (Resolve-Path -LiteralPath $staging).Path
    $resolvedRelease = (Resolve-Path -LiteralPath $release).Path
    if ((Split-Path -Parent $resolvedStaging) -eq $resolvedRelease -and
        (Split-Path -Leaf $resolvedStaging) -match '^package-[a-f0-9]{32}$') {
        Remove-Item -LiteralPath $resolvedStaging -Recurse -Force
    }
}
