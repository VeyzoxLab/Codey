param(
    [Parameter(Mandatory)]
    [ValidateSet('community','official')]
    [string]$Variant
)
$Variant = $Variant.ToLowerInvariant()
. (Join-Path $PSScriptRoot 'msix.ps1')
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
Add-Type -AssemblyName System.IO.Compression
$root = (Get-Item -LiteralPath (Join-Path $PSScriptRoot '..')).FullName
$release = Join-Path $root "release/$Variant"
$stage = Join-Path $release ('.stage-' + [guid]::NewGuid().ToString('N'))
$publish = [ordered]@{}

# Only named outputs from this run may be published. Keep temporary files on
# the destination volume so each replacement is a single filesystem operation.
function Add-CodeyOutput([string]$Name, [string]$Destination) {
    $publish[$Name] = Join-Path $release $Destination
    return Join-Path $stage $Name
}

function Write-CodeyArchive([string]$Name, [hashtable]$Files) {
    $path = Add-CodeyOutput "$Name.zip" "$Name.zip"
    $expected = @{}
    $zip = [IO.Compression.ZipFile]::Open($path, [IO.Compression.ZipArchiveMode]::Create)
    try {
        foreach ($key in ($Files.Keys | Sort-Object)) {
            $source = Get-Item -Force -LiteralPath $Files[$key]
            if ($source.PSIsContainer -or ($source.Attributes -band [IO.FileAttributes]::ReparsePoint) -or
                ($key -cne '.env.example' -and $key -match '(^|/)(\.\.?|\.env[^/]*|\.tools|node_modules|qa-output|target)(/|$)|[\\:]|\.sqlite')) {
                throw "Unexpected packaging input $key"
            }
            $entry = "$Name/$key"
            $expected[$entry] = (Get-FileHash -Algorithm SHA256 -LiteralPath $source.FullName).Hash
            [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $source.FullName, $entry) | Out-Null
        }
    } finally { $zip.Dispose() }

    # Open the completed archive independently and decompress every entry.
    $check = [IO.Compression.ZipFile]::OpenRead($path)
    try {
        foreach ($entry in $check.Entries) {
            $inputStream = $entry.Open()
            try {
                $hash = (Get-FileHash -InputStream $inputStream -Algorithm SHA256).Hash
            } finally { $inputStream.Dispose() }
            if ($hash -ne $expected[$entry.FullName]) { throw "Invalid entry $($entry.FullName)" }
            $expected.Remove($entry.FullName)
        }
        if ($expected.Count -or !$check.Entries.Count) { throw "Incomplete archive $Name" }
        Write-Output "$Name ($($check.Entries.Count) files)"
    } finally { $check.Dispose() }
}

[IO.Directory]::CreateDirectory($stage) | Out-Null
$lock = $null
try {
    $lock = [IO.FileStream]::new((Join-Path $release '.packaging'), [IO.FileMode]::OpenOrCreate,
        [IO.FileAccess]::ReadWrite, [IO.FileShare]::None, 1, [IO.FileOptions]::DeleteOnClose)
    $cargo = Get-Content -Raw -LiteralPath (Join-Path $root 'Cargo.toml')
    if ($cargo -notmatch '(?m)^version\s*=\s*"([^"]+)"') { throw 'Missing Cargo version' }
    $cargoVersion = $Matches[1]
    $versionPath = Join-Path $root 'VERSION'
    if (!(Test-Path -LiteralPath $versionPath -PathType Leaf)) { throw 'Missing VERSION file' }
    $version = (Get-Content -Raw -LiteralPath $versionPath).Trim()
    if ($version -cnotmatch '^\d+\.\d+\.\d+(\.\d+)?$') { throw 'Invalid VERSION file' }
    $prefix = ($version.Split('.')[0..2] -join '.')
    if ($cargoVersion -cne $prefix) { throw "Cargo.toml version $cargoVersion must match VERSION prefix $prefix" }
    $heading = Get-Content -TotalCount 1 -LiteralPath (Join-Path $root 'README.md')
    if ($heading.Trim() -ne "# Codey $version") { throw "Update README.md for Codey $version" }

    $appManifest = New-CodeyManifest -Variant $Variant -Version $version
    $exe = Add-CodeyOutput 'Codey.exe' 'Codey.exe'
    $target = if ($Variant -eq 'official') { 'target/official' } else { 'target' }
    Copy-Item -LiteralPath (Join-Path $root "$target/release/codey.exe") -Destination $exe
    $binary = Get-Item -LiteralPath $exe
    if (!$binary.Length -or $binary.VersionInfo.ProductName -ne 'Codey' -or
        $binary.VersionInfo.FileVersion -ne $version -or
        $binary.VersionInfo.ProductVersion -ne $version) { throw "Rebuild Codey $version before packaging" }

    # Avoid recursively including workspace snapshots, profiles or secret files.
    $common = @{}
    foreach ($key in @('.env.example', 'supabase/migrations/20261230000000_codey_sync.sql', 'README.md', 'README.vi.md', 'docs/ARCHITECTURE.md', 'public/logos/Lobe-Icons-LICENSE.txt')) {
        $common[$key] = Join-Path $root $key
    }
    foreach ($key in @('LICENSE', 'LICENSE.md', 'LICENSE.txt', 'docs/thinking.gif','docs/logo.html','docs/logo.gif','docs/mascot.gif')) {
        $file = Join-Path $root $key
        if (Test-Path -LiteralPath $file -PathType Leaf) { $common[$key] = $file }
    }
    foreach ($dir in @('docs', 'docs/licenses')) {
        foreach ($file in Get-ChildItem -LiteralPath (Join-Path $root $dir) -File) {
            if ($file.Extension -eq '.md' -or ($dir -eq 'docs/licenses' -and $file.Extension -eq '.txt')) {
                $common["$dir/$($file.Name)"] = $file.FullName
            }
        }
    }
    foreach ($shot in @('home','board','changes-panel','model-picker','settings','approval','providers','chatgpt-login')) {
        $doc = "docs/$shot.png"
        if (Test-Path -LiteralPath (Join-Path $root $doc) -PathType Leaf) {
            $common[$doc] = Join-Path $root $doc
        }
    }
    $msix = Add-CodeyOutput 'Codey-Windows-x64.msix' 'Codey-Windows-x64.msix'
    Write-CodeyMsix -Manifest $appManifest -Exe $exe -Output $msix
    Write-CodeyArchive 'Codey-Windows-x64' ($common + @{'Codey.exe' = $exe})
    $sources = $common.Clone()
    foreach ($key in @('AGENTS.md','README.vi.md','.github/workflows/checks.yml','.github/workflows/windows-candidate.yml','.github/pull_request_template.md','.github/ISSUE_TEMPLATE/bug.md','.github/ISSUE_TEMPLATE/feature.md','SECURITY.md','CONTRIBUTING.md','CHANGELOG.md','rattle/MODULE.bazel','rattle/.bazelrc','.graphifyignore','.gitignore','.prettierrc','Cargo.toml','Cargo.lock','build.rs','index.html',
        'tsconfig.json','vite.config.mjs','package.json','package-lock.json','assets/codey.ico','assets/codey-icon.png','installer/AppxManifest.xml','installer/store.example.json','VERSION',
        'rattle/BUILD.bazel','rattle/src/lib.rt','public/mark.svg','public/priority.js','public/priority.wasm')) {
        $sources[$key] = Join-Path $root $key
    }
    $types = @{
        'src' = '.rs'; 'src/agent' = '.rs'; 'src/providers' = '.rs'; 'src/sandbox' = '.rs'; 'ui' = @('.tsx','.ts','.css','.svg'); 'tests' = @('.mjs','.ps1'); 'public/logos' = '.svg'
        'blood' = @('.blood','.mjs','.md'); 'scripts' = @('.mjs','.ps1','.sh')
    }
    foreach ($dir in $types.Keys) {
        foreach ($file in Get-ChildItem -LiteralPath (Join-Path $root $dir) -File) {
            if ($file.Extension -in $types[$dir]) { $sources["$dir/$($file.Name)"] = $file.FullName }
        }
    }
    Write-CodeyArchive 'Codey-Source' $sources
    $manifest = Add-CodeyOutput 'SHA256SUMS.txt' 'SHA256SUMS.txt'
    $lines = foreach ($name in @('Codey-Source.zip','Codey-Windows-x64.zip','Codey.exe','Codey-Windows-x64.msix')) {
        $hash = (Get-FileHash -LiteralPath (Join-Path $stage $name) -Algorithm SHA256).Hash
        "$hash  $name"
    }
    Set-Content -LiteralPath $manifest -Encoding ascii -Value $lines

    # Publish the manifest last. A locked destination rolls the entire set back.
    $done = [Collections.Generic.Stack[string]]::new()
    try {
        foreach ($name in $publish.Keys) {
            $path = Join-Path $stage $name
            $dest = $publish[$name]
            if ([IO.File]::Exists($dest)) {
                [IO.File]::Replace($path, $dest, "$path.previous")
            } else { [IO.File]::Move($path, $dest) }
            $done.Push($name)
        }
    } catch {
        while ($done.Count) {
            $name = $done.Pop()
            $path = Join-Path $stage $name
            $dest = $publish[$name]
            if ([IO.File]::Exists("$path.previous")) {
                [IO.File]::Replace("$path.previous", $dest, $path)
            } else { [IO.File]::Move($dest, $path) }
        }
        throw
    }
    foreach ($name in $publish.Keys) { [IO.File]::Delete((Join-Path $stage "$name.previous")) }
    Write-Output "Published Codey $version"
} finally {
    if ($lock) { $lock.Dispose() }
    foreach ($name in $publish.Keys) { [IO.File]::Delete((Join-Path $stage $name)) }
    # Preserve recovery copies if a destination also failed during rollback.
    if (![IO.Directory]::GetFileSystemEntries($stage).Length) { [IO.Directory]::Delete($stage) }
}
