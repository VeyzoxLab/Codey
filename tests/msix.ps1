param([ValidateSet('community','official')][string]$Variant = 'community')
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $root 'scripts/msix.ps1')
$release = Join-Path $root "release/$Variant"
$package = Join-Path $release 'Codey-Windows-x64.msix'
$exe = Join-Path $release 'Codey.exe'
$version = (Get-Item -LiteralPath $exe).VersionInfo.ProductVersion
$expected = New-CodeyManifest -Variant $Variant -Version $version

# Exercise the configuration parser with synthetic values only.
$fixture = @{
    Name = '12345.TestCodey'
    Publisher = 'CN=01234567-89ab-cdef-0123-456789abcdef'
    PublisherDisplayName = 'Test & Co'
    DisplayName = 'Test Codey'
}
$store = New-CodeyManifest official '0.4.2' ($fixture | ConvertTo-Json)
[xml]$parsed = $store.OuterXml
if ($parsed.Package.Identity.Name -cne $fixture.Name -or
    $parsed.Package.Identity.Version -cne '1.4.2.0' -or
    $parsed.Package.Identity.Publisher -cne $fixture.Publisher -or
    $parsed.Package.Properties.PublisherDisplayName -cne $fixture.PublisherDisplayName -or
    $parsed.Package.Properties.DisplayName -cne $fixture.DisplayName -or
    $parsed.GetElementsByTagName('uap:VisualElements').Item(0).GetAttribute('DisplayName') -cne $fixture.DisplayName) {
    throw 'Incorrect mapping of Store identity'
}
$fourPart = New-CodeyManifest official '0.4.2.1' ($fixture | ConvertTo-Json)
if ($fourPart.Package.Identity.Version -cne '1.4.2.1') { throw 'Incorrect mapping of four-part version' }
$community = New-CodeyManifest community '1.0.0' ($fixture | ConvertTo-Json)
if ($community.Package.Identity.Name -ne 'Codey.Community' -or
    $community.Package.Identity.Version -ne '2.0.0.0') { throw 'Community isolation or version failure' }
foreach ($key in $fixture.Keys) {
    $bad = $fixture.Clone()
    $bad.Remove($key)
    $rejected = $false
    try { $null = New-CodeyManifest official '0.4.2' ($bad | ConvertTo-Json) }
    catch { $rejected = $_.Exception.Message -match 'Partner Center' }
    if (!$rejected) { throw "Accepted missing $key" }
}
$fixture.Name = 'Codey.Community'
$rejected = $false
try { $null = New-CodeyManifest official '0.4.2' ($fixture | ConvertTo-Json) }
catch { $rejected = $_.Exception.Message -match 'Partner Center' }
if (!$rejected) { throw 'Community identity accepted for Store' }
Write-Output 'Store field validation, XML escaping and variant isolation passed'

$lines = Get-Content -LiteralPath (Join-Path $release 'SHA256SUMS.txt')
foreach ($name in 'Codey-Windows-x64.msix','Codey-Source.zip','Codey-Windows-x64.zip','Codey.exe') {
    $hash = (Get-FileHash -LiteralPath (Join-Path $release $name)).Hash
    if ($lines -notcontains "$hash  $name") { throw "Invalid release checksum for $name" }
}
Add-Type -AssemblyName System.IO.Compression.FileSystem
$source = [IO.Compression.ZipFile]::OpenRead((Join-Path $release 'Codey-Source.zip'))
try {
    $paths = $source.Entries.FullName
    if ($paths -match '/(store\.local\.json|\.env\.official|[^/]+\.pfx|[^/]+\.msi)$') {
        throw 'Private settings or stale installer in source archive'
    }
    foreach ($file in 'scripts/msix.ps1','tests/msix.ps1','installer/AppxManifest.xml','installer/store.example.json','VERSION') {
        if ($paths -notcontains "Codey-Source/$file") { throw "Missing source file $file" }
    }
} finally { $source.Dispose() }

$qa = [IO.Directory]::CreateDirectory((Join-Path $root 'qa-output')).FullName
$work = Join-Path $qa ('msix-' + [guid]::NewGuid().ToString('N'))
$unpack = Join-Path $work 'unpacked'
[IO.Directory]::CreateDirectory($work) | Out-Null
$previous = $env:CODEY_HOME
try {
    $tool = Get-CodeyMakeAppx
    & $tool unpack /p $package /d $unpack /no | Out-Null
    if ($LASTEXITCODE) { throw 'Cannot extract MSIX' }
    [xml]$actual = Get-Content -Raw -Encoding UTF8 -LiteralPath (Join-Path $unpack 'AppxManifest.xml')
    if ($actual.DocumentElement.OuterXml -cne $expected.DocumentElement.OuterXml) { throw 'Incorrect manifest' }
    if ($actual.Package.Identity.ProcessorArchitecture -cne 'x64' -or
        $actual.Package.Applications.Application.EntryPoint -cne 'Windows.FullTrustApplication' -or
        $actual.Package.Applications.Application.Executable -cne 'Codey.exe') { throw 'Unexpected MSIX application' }
    $binary = Join-Path $unpack 'Codey.exe'
    if ((Get-FileHash -LiteralPath $exe).Hash -ne (Get-FileHash -LiteralPath $binary).Hash) {
        throw 'Unpacked binary mismatch'
    }
    Add-Type -AssemblyName System.Drawing
    $sizes = @{StoreLogo=50; Square44x44Logo=44; Square150x150Logo=150}
    foreach ($logo in $sizes.Keys) {
        $image = [Drawing.Image]::FromFile((Join-Path $unpack "Assets/$logo.png"))
        try {
            if ($image.Width -ne $sizes[$logo] -or $image.Height -ne $sizes[$logo]) {
                throw "Invalid MSIX logo size $logo"
            }
        } finally { $image.Dispose() }
    }
    Write-Output 'Checksums, manifest, source archive, application and logo sizes passed'
    $env:CODEY_HOME = Join-Path $work 'profile'
    $probe = Start-Process -FilePath $binary -ArgumentList '--smoke' -WindowStyle Hidden -PassThru
    if (!$probe.WaitForExit(60000)) {
        $probe.Kill()
        throw 'Unpacked smoke check timed out'
    }
    if ($probe.ExitCode -ne 0) { throw "Unpacked smoke check failed $($probe.ExitCode)" }
    Write-Output "WebView2 smoke check passed for unpacked $Variant MSIX"
} finally {
    $env:CODEY_HOME = $previous
    $resolved = (Get-Item -LiteralPath $work).FullName
    if ($resolved -eq $work -and (Split-Path -Parent $resolved) -eq $qa -and
        (Split-Path -Leaf $resolved) -match '^msix-[a-f0-9]{32}$') {
        # WebView2 may still be releasing its profile immediately after the host exits.
        for ($attempt=0; $attempt -lt 10; $attempt++) {
            try { Remove-Item -LiteralPath $resolved -Recurse -Force; break }
            catch { if ($attempt -eq 9) { throw }; Start-Sleep -Milliseconds 300 }
        }
    }
}
