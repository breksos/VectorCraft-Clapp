# Builds VectorCraft for Windows and packs it as a clapp: clapp/out/com.breksos.vectorcraft-windows-x64.clapp.
param(
    # The cargo profile to build and take the programs from.
    [string]$Profile = 'release',
    [switch]$SkipBuild
)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
if (-not $SkipBuild) {
    Push-Location $root
    try { cargo build --locked -j 3 --profile $Profile -p vectorcraft -p vectorcraft-agent } finally { Pop-Location }
    if ($LASTEXITCODE -ne 0) { throw 'the build failed' }
}
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'target' }
$built = Join-Path $target $Profile

# The folder that becomes the package: only what is listed here goes in.
$pkg = Join-Path $PSScriptRoot 'pkg'
if (Test-Path $pkg) { Remove-Item $pkg -Recurse -Force }
foreach ($dir in 'bin', 'assets', 'licenses') { [void](New-Item -ItemType Directory -Force (Join-Path $pkg $dir)) }
Copy-Item (Join-Path $PSScriptRoot 'clatch.json') $pkg
Copy-Item (Join-Path $PSScriptRoot 'assets\*.png') (Join-Path $pkg 'assets')
Copy-Item (Join-Path $built 'vectorcraft.exe'), (Join-Path $built 'vectorcraft-agent.exe') (Join-Path $pkg 'bin')
Get-ChildItem $root -File | Where-Object { $_.Name -match '^(LICENSE|NOTICE|ATTRIBUTION\.md|ASSETS\.md|THIRD)' } | Copy-Item -Destination (Join-Path $pkg 'licenses')

$clatch = Get-Command clatch -ErrorAction SilentlyContinue
$clatch = if ($clatch) { $clatch.Source } else { Join-Path $env:LOCALAPPDATA 'Clatch\bin\clatch.exe' }
$out = Join-Path $PSScriptRoot 'out'
[void](New-Item -ItemType Directory -Force $out)
if (Test-Path $clatch) {
    & $clatch validate $pkg
    if ($LASTEXITCODE -ne 0) { throw 'the package does not meet the contract' }
    Push-Location $out
    try { & $clatch pack $pkg } finally { Pop-Location }
    if ($LASTEXITCODE -ne 0) { throw 'packing failed' }
} else {
    # No Clatch on this machine (a CI runner): check the parts of the contract (docs/format.md) that
    # a broken package would trip over, then zip the folder the way `clatch pack` does.
    Write-Host 'clatch is not installed: checking the manifest here and zipping the package directly'
    $m = Get-Content (Join-Path $pkg 'clatch.json') -Raw | ConvertFrom-Json
    foreach ($field in 'manifestVersion', 'id', 'name', 'description', 'version', 'protocol') {
        if (-not $m.$field) { throw "clatch.json has no $field" }
    }
    if ($m.id -match '[/\\]|\.\.') { throw "the id '$($m.id)' is not path-segment safe" }
    if (@($m.launch.PSObject.Properties | Where-Object { $_.Name -in 'macos', 'windows', 'linux' }).Count -ne 1) { throw 'launch must name exactly one OS' }
    $files = @($m.launch.windows, "$($m.connector.cliBin).exe", $m.icon, $m.banner) | Where-Object { $_ }
    foreach ($file in $files) {
        if ($file -match '(^|[/\\])\.\.([/\\]|$)|^[/\\]|:') { throw "the path '$file' leaves the package" }
        if (-not (Test-Path (Join-Path $pkg $file) -PathType Leaf)) { throw "the package lacks $file" }
    }
    $zip = Join-Path $out "$($m.id)-windows-x64.clapp"
    if (Test-Path $zip) { Remove-Item $zip -Force }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::Open($zip, 'Create')
    try {
        foreach ($f in Get-ChildItem $pkg -Recurse -File) {
            $name = $f.FullName.Substring($pkg.Length + 1).Replace('\', '/')
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $f.FullName, $name, 'Optimal')
        }
    } finally { $archive.Dispose() }
}
Get-ChildItem $out -File | Select-Object Name, Length
