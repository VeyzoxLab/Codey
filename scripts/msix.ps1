# Loaded by package.ps1. Community does not consult the Official identity.
# npm started from PowerShell 7 can pass its module search path to Windows
# PowerShell 5.1. Load the matching built-in utility module for Get-FileHash.
if ($PSVersionTable.PSEdition -eq 'Desktop') {
    Import-Module "$PSHOME\Modules\Microsoft.PowerShell.Utility\Microsoft.PowerShell.Utility.psd1" -ErrorAction Stop
}

function New-CodeyManifest {
    param(
        [Parameter(Mandatory)][ValidateSet('community','official')][string]$Variant,
        [Parameter(Mandatory)][string]$Version,
        [string]$StoreIdentity = $env:CODEY_STORE_IDENTITY
    )
    $installer = Join-Path $PSScriptRoot '../installer'
    $manifest = [xml](Get-Content -LiteralPath (Join-Path $installer 'AppxManifest.xml') -Encoding UTF8 -Raw)
    $identity = $manifest.Package.Identity
    if ($Version -cnotmatch '^\d+\.\d+\.\d+(\.\d+)?$') { throw 'Expected major.minor.patch or major.minor.patch.revision' }
    $parts = $Version.Split('.')
    $v = [version]$Version
    $revision = if ($parts.Count -eq 4) { [int]$parts[3] } else { 0 }
    # MSIX requires a nonzero first field. Keep this offset for all future releases.
    if ($v.Major -ge 65535 -or $v.Minor -gt 65535 -or $v.Build -gt 65535 -or $revision -gt 65535) {
        throw 'Version outside MSIX range'
    }
    $identity.Version = '{0}.{1}.{2}.{3}' -f ($v.Major + 1),$v.Minor,$v.Build,$revision
    if ($Variant -eq 'official') {
        $config = Join-Path $installer 'store.local.json'
        if (!$StoreIdentity -and (Test-Path -LiteralPath $config -PathType Leaf)) {
            $StoreIdentity = Get-Content -LiteralPath $config -Raw -Encoding UTF8
        }
        if (!$StoreIdentity) {
            throw 'Set Partner Center product identity in installer/store.local.json or CODEY_STORE_IDENTITY. See docs/MSIX.md.'
        }
        $store = ConvertFrom-Json -InputObject $StoreIdentity -ErrorAction Stop
        foreach ($key in 'Name','Publisher','PublisherDisplayName','DisplayName') {
            $value = $store.$key
            if ($value -isnot [string] -or !$value.Trim() -or $value.Trim() -cne $value -or $value -match '[\x00-\x1f]') {
                throw "Check Partner Center field $key"
            }
        }
        if ($store.Name -cnotmatch '^[A-Za-z0-9.-]{3,50}$' -or $store.Name -eq $identity.Name -or
            $store.Publisher -cnotmatch '^CN=.+' -or $store.Publisher -eq $identity.Publisher -or
            $store.Publisher -match 'OID\.2\.25\.311729368913984317654407730594956997722') {
            throw 'Use the exact Official Name and Publisher provided by Partner Center.'
        }
        $identity.Name = $store.Name
        $identity.Publisher = $store.Publisher
        $manifest.Package.Properties.PublisherDisplayName = $store.PublisherDisplayName
        $manifest.Package.Properties.DisplayName = $store.DisplayName
        $visual = $manifest.GetElementsByTagName('uap:VisualElements').Item(0)
        $visual.SetAttribute('DisplayName', $store.DisplayName)
    }
    return $manifest
}

function Get-CodeyMakeAppx {
    $kits = (Get-ItemProperty -Path 'HKLM:\SOFTWARE\Microsoft\Windows Kits\Installed Roots' -ErrorAction SilentlyContinue).KitsRoot10
    if (!$kits) { $kits = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Windows Kits\10' }
    $tool = Get-ChildItem -Path (Join-Path $kits 'bin\10.*\x64\makeappx.exe') -File -ErrorAction SilentlyContinue |
        Sort-Object { [version]$_.Directory.Parent.Name } -Descending | Select-Object -First 1
    if (!$tool) { throw 'Install the Windows 10 or 11 SDK with x64 MakeAppx.exe.' }
    return $tool.FullName
}

function Write-CodeyMsix {
    param(
        [Parameter(Mandatory)][xml]$Manifest,
        [Parameter(Mandatory)][string]$Exe,
        [Parameter(Mandatory)][string]$Output
    )
    $makeAppx = Get-CodeyMakeAppx
    $repo = Split-Path -Parent $PSScriptRoot
    $releaseRoot = (Get-Item -LiteralPath (Join-Path $repo 'release')).FullName
    $parent = (Get-Item -LiteralPath (Split-Path -Parent $Output)).FullName
    if (!$parent.StartsWith($releaseRoot + '\',[StringComparison]::OrdinalIgnoreCase)) {
        throw 'MSIX staging must be under release/'
    }
    $work = Join-Path $parent ('msix-' + [guid]::NewGuid().ToString('N'))
    $payload = Join-Path $work 'payload'
    $unpacked = Join-Path $work 'unpacked'
    $assets = Join-Path $payload 'Assets'
    [IO.Directory]::CreateDirectory($assets) | Out-Null
    try {
        $Manifest.Save((Join-Path $payload 'AppxManifest.xml'))
        Copy-Item -LiteralPath $Exe -Destination (Join-Path $payload 'Codey.exe')
        foreach ($item in 'LICENSE','docs/PRIVACY.md','docs/CODE_SIGNING.md','public/logos/Lobe-Icons-LICENSE.txt',
            'docs/licenses/Inter.txt','docs/licenses/Lucide.txt','docs/licenses/React.txt','docs/licenses/ReactDOM.txt','docs/licenses/provider-logos.md') {
            $source = Get-Item -LiteralPath (Join-Path $repo $item)
            if ($source.Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Unexpected link $item" }
            Copy-Item -LiteralPath $source.FullName -Destination $payload
        }

        Add-Type -AssemblyName System.Drawing
        $sizes = @{StoreLogo=50; Square44x44Logo=44; Square150x150Logo=150}
        $icon = [Drawing.Image]::FromFile((Join-Path $repo 'assets/codey-icon.png'))
        try {
            foreach ($logo in $sizes.Keys) {
                $size = $sizes[$logo]
                $bitmap = [Drawing.Bitmap]::new($size, $size)
                try {
                    $graphics = [Drawing.Graphics]::FromImage($bitmap)
                    try {
                        $graphics.InterpolationMode = [Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
                        $graphics.DrawImage($icon, 0, 0, $size, $size)
                    } finally { $graphics.Dispose() }
                    $bitmap.Save((Join-Path $assets "$logo.png"), [Drawing.Imaging.ImageFormat]::Png)
                } finally { $bitmap.Dispose() }
            }
        } finally { $icon.Dispose() }

        # Keep SDK manifest validation on. Reject missing files or altered payloads.
        & $makeAppx pack /d $payload /p $Output /h SHA256 /no
        if ($LASTEXITCODE -ne 0) { throw 'MakeAppx pack failed' }
        & $makeAppx unpack /p $Output /d $unpacked /no
        if ($LASTEXITCODE -ne 0) { throw 'MakeAppx unpack failed' }
        foreach ($source in Get-ChildItem -LiteralPath $payload -Recurse -File) {
            $relative = $source.FullName.Substring($payload.Length + 1)
            $copy = Join-Path $unpacked $relative
            if ((Get-FileHash -LiteralPath $source.FullName).Hash -ne (Get-FileHash -LiteralPath $copy).Hash) {
                throw "MSIX payload mismatch in $relative"
            }
        }
        $identity = $Manifest.Package.Identity
        Write-Output "Verified MSIX $($identity.Name) $($identity.Version) (x64)"
    } finally {
        $resolved = (Get-Item -LiteralPath $work).FullName
        if ($resolved -eq $work -and (Split-Path -Parent $resolved) -eq $parent -and
            (Split-Path -Leaf $resolved) -match '^msix-[a-f0-9]{32}$') {
            Remove-Item -LiteralPath $resolved -Recurse -Force
        }
    }
}
