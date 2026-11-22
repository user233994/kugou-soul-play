param([string]$Configuration = 'Release', [string]$Variant = 'FmStrategies-Defaults', [switch]$Offline)
if($Variant -and $Variant -notmatch '^[A-Za-z0-9-]+$'){throw 'Invalid variant'}
$bundleName=if($Variant){"Soul-Kugou-$Variant-Portable"}else{'Soul-Kugou-Portable'}
$ErrorActionPreference='Stop'
$root=Split-Path -Parent $PSScriptRoot
Set-Location $root
$dotnet=Join-Path $root '.build-tools/dotnet/dotnet.exe'
if(-not (Test-Path -LiteralPath $dotnet)){$dotnet=(Get-Command dotnet -ErrorAction Stop).Source}
$cmake='C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin'
if(Test-Path -LiteralPath $cmake){$env:PATH="$cmake;$env:PATH";$env:CMAKE_GENERATOR='Visual Studio 17 2022'}
New-Item -ItemType Directory -Force (Join-Path $root 'verification') | Out-Null
$cargoOptions=@('--locked')
$publishOptions=@()
$project=Join-Path $root 'KugouMusic.NET/src/Apps/KugouAvaloniaPlayer/KugouAvaloniaPlayer.csproj'
if($Offline){
    $env:CARGO_NET_OFFLINE='true'
    $env:DOTNET_CLI_TELEMETRY_OPTOUT='1'
    $env:DOTNET_SKIP_FIRST_TIME_EXPERIENCE='1'
    $env:DOTNET_CLI_WORKLOAD_UPDATE_NOTIFY_DISABLE='true'
    $env:NUGET_CERT_REVOCATION_MODE='offline'
    $cargoOptions+='--offline'
    $publishOptions+='--no-restore'
}
& cargo build @cargoOptions --release --manifest-path (Join-Path $root 'Soul-engine/Cargo.toml') -p soul-playback-host -j 3
if($LASTEXITCODE -ne 0){throw 'Soul host build failed'}
# A clean source export has no obj/project.assets.json. In offline mode restore
# from the global NuGet cache using an empty local feed before --no-restore.
if($Offline){
    $offlineFeed=Join-Path $root 'verification/offline-empty-nuget-feed'
    New-Item -ItemType Directory -Force -Path $offlineFeed | Out-Null
    & $dotnet restore $project --source $offlineFeed -r win-x64 '-p:TargetFramework=net10.0-windows10.0.19041.0' '-p:TargetFrameworks=net10.0-windows10.0.19041.0' -p:SelfContained=true -p:PublishTrimmed=false -p:NuGetAudit=false
    if($LASTEXITCODE -ne 0){throw 'Offline restore failed; required NuGet packages must already be cached'}
}
& $dotnet publish $project @publishOptions -c $Configuration -r win-x64 --self-contained true '-p:TargetFramework=net10.0-windows10.0.19041.0' '-p:TargetFrameworks=net10.0-windows10.0.19041.0' -p:PublishTrimmed=false -p:NuGetAudit=false -m:2 -o (Join-Path $root "release/$bundleName")
if($LASTEXITCODE -ne 0){throw 'Application publish failed'}
& python (Join-Path $root 'scripts/package.py') --variant $Variant
if($LASTEXITCODE -ne 0){throw 'Packaging failed'}
