param(
    [string]$Output = ".\dist\nexora-1.21.1-local"
)

$ErrorActionPreference = "Stop"
$Root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$Release = Join-Path $Root "target\release"
$Destination = Join-Path $Root $Output
$Required = @(
    "horizon-client-1-21-1.exe",
    "horizon-ctl.exe",
    "horizon-prepare.exe"
)

foreach ($Name in $Required) {
    $Path = Join-Path $Release $Name
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        throw "Missing $Path. Build the 1.21.1 client and workspace release binaries first."
    }
}

if (Test-Path -LiteralPath $Destination) {
    Remove-Item -LiteralPath $Destination -Recurse -Force
}
New-Item -ItemType Directory -Path $Destination -Force | Out-Null

foreach ($Name in $Required) {
    Copy-Item -LiteralPath (Join-Path $Release $Name) -Destination $Destination
}

$PrepareSources = Join-Path $Root "crates\horizon-prepare"
$ExporterSources = Join-Path $Root "mods\horizon\src\test\java\dev\horizonlab\parity"
if (-not (Test-Path -LiteralPath $PrepareSources -PathType Container)) {
    throw "Missing horizon-prepare sources: $PrepareSources"
}
if (-not (Test-Path -LiteralPath $ExporterSources -PathType Container)) {
    throw "Missing vanilla exporter sources: $ExporterSources"
}

New-Item -ItemType Directory -Path (Join-Path $Destination "crates") -Force | Out-Null
Copy-Item -LiteralPath $PrepareSources -Destination (Join-Path $Destination "crates") -Recurse
$ExporterRoot = Join-Path $Destination "mods\horizon\src\test\java\dev\horizonlab"
New-Item -ItemType Directory -Path $ExporterRoot -Force | Out-Null
Copy-Item -LiteralPath $ExporterSources -Destination $ExporterRoot -Recurse

Copy-Item -LiteralPath (Join-Path $Root "ports\1.21.1\research-lock.json") -Destination (Join-Path $Destination "research-lock.json")
Copy-Item -LiteralPath (Join-Path $Root "ports\1.21.1\target.json") -Destination (Join-Path $Destination "target.json")
$PortDestination = Join-Path $Destination "ports"
New-Item -ItemType Directory -Path $PortDestination -Force | Out-Null
Copy-Item -LiteralPath (Join-Path $Root "ports\1.21.1") -Destination $PortDestination -Recurse

# The 1.21.1 launcher preparation path uses the mapping-aware Python pipeline.
# Bundle its local helper modules and the JDK ASM remapper source beside the release.
$ToolsSource = Join-Path $Root "tools"
$ToolsDestination = Join-Path $Destination "tools"
New-Item -ItemType Directory -Path $ToolsDestination -Force | Out-Null
Get-ChildItem -LiteralPath $ToolsSource -File -Filter "*.py" |
    Copy-Item -Destination $ToolsDestination
$JavaToolsSource = Join-Path $ToolsSource "java"
if (Test-Path -LiteralPath $JavaToolsSource -PathType Container) {
    $JavaToolsDestination = Join-Path $ToolsDestination "java"
    New-Item -ItemType Directory -Path $JavaToolsDestination -Force | Out-Null
    Get-ChildItem -LiteralPath $JavaToolsSource -Force |
        Copy-Item -Destination $JavaToolsDestination -Recurse
}
if (-not (Test-Path -LiteralPath (Join-Path $ToolsDestination "prepare_1_21_1.py") -PathType Leaf)) {
    throw "The packaged 1.21.1 mapping-aware preparation script is missing."
}

$Lock = Get-Content -LiteralPath (Join-Path $Destination "research-lock.json") -Raw | ConvertFrom-Json
if ($Lock.minecraft.version -ne "1.21.1" -or $Lock.minecraft.java_major -ne 21) {
    throw "The packaged research lock does not target Minecraft 1.21.1 with Java 21."
}

Write-Host "Created local launcher package: $Destination"
Write-Host "Minecraft target: $($Lock.minecraft.version)"
Write-Host "Client: $((Get-Item (Join-Path $Destination "horizon-client-1-21-1.exe")).Length) bytes"
Write-Host "This package is not a claim that the 1.21.1 gameplay port is complete."
