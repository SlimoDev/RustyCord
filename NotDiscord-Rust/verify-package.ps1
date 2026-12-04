param([string]$Root = (Join-Path $PSScriptRoot 'target\installer-payload'))
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'scripts\runtime-inventory.ps1')
$packageRoot = (Resolve-Path -LiteralPath $Root).Path
$base = [IO.Path]::GetFullPath($packageRoot).TrimEnd('\')
function Package-Path([string]$Relative) {
    if([IO.Path]::IsPathRooted($Relative)){throw 'La ruta del paquete debe ser relativa.'}
    $path=[IO.Path]::GetFullPath((Join-Path $base $Relative))
    if(!$path.StartsWith($base+'\',[StringComparison]::OrdinalIgnoreCase)){throw 'Ruta fuera del paquete.'}
    if(!(Test-Path -LiteralPath $path -PathType Leaf)){throw "Falta $Relative"}
    if((Get-Item -LiteralPath $path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint){throw 'El paquete no admite enlaces.'}
    $path
}
$exe=Package-Path 'NotDiscord.exe'
$addon=Package-Path 'NotDiscord.Media.node'
$version=Get-Content -LiteralPath (Package-Path 'version.json') -Raw -Encoding UTF8 | ConvertFrom-Json
if ($version.schema -notin @(1,2) -or !(($version.variant -ceq 'plus' -and $version.branch -ceq 'codex/notdiscord-plus') -or ($version.variant -ceq 'standard' -and $version.branch -ceq 'NotDiscord')) -or $version.version -notmatch '^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$') {throw 'Versionamiento de paquete inválido.'}
foreach($asset in @('discord.ico','UNICODE-LICENSE.txt','SYMPHONIA-LICENSE-MPL-2.0.txt','WINIT-LICENSE-APACHE-2.0.txt','STICKER-LICENSES.txt','media-runtime\resources\app\main.cjs','media-runtime\resources\app\package.json','media-runtime\resources\standalone_modules\discord_voice\discord_voice.node')){ $null=Package-Path $asset }
$config=Get-Content -LiteralPath (Package-Path 'runtime.json') -Raw | ConvertFrom-Json
$hostExe=Package-Path $config.MediaHostExe
$numericVersion=[version](($version.version -split '[-+]',2)[0])
if ($version.variant -ceq 'standard' -and $numericVersion -ge [version]'0.18.0') {
    $clientInfo=(Get-Item -LiteralPath $exe).VersionInfo
    if ($clientInfo.FileDescription -cne 'NotDiscord' -or $clientInfo.ProductName -cne 'NotDiscord' -or $clientInfo.OriginalFilename -cne 'NotDiscord.exe' -or $clientInfo.FileVersion -cne $version.version -or $clientInfo.ProductVersion -cne $version.version) {
        throw 'La identidad de Windows del cliente difiere de la versión del paquete.'
    }
    $hostInfo=(Get-Item -LiteralPath $hostExe).VersionInfo
    if ($hostInfo.FileDescription -cne $clientInfo.FileDescription -or $hostInfo.ProductName -cne $clientInfo.ProductName) {
        throw 'El host multimedia difiere del nombre de producto de Windows del cliente.'
    }
}
$native=[IO.Path]::GetFullPath((Join-Path $base $config.NativeRoot))
if(!$native.StartsWith($base+'\',[StringComparison]::OrdinalIgnoreCase) -or !(Test-Path -LiteralPath $native -PathType Container)){throw 'Runtime nativo fuera del paquete.'}
$null=Assert-RuntimeInventory (Join-Path $base 'media-runtime')
$allowedRoot=@('NotDiscord.exe','NotDiscord.Media.node','runtime.json','version.json','discord.ico','UNICODE-LICENSE.txt','SYMPHONIA-LICENSE-MPL-2.0.txt','WINIT-LICENSE-APACHE-2.0.txt','STICKER-LICENSES.txt','ABRIR_NOTDISCORD_RUST.cmd','media-runtime')
foreach($entry in Get-ChildItem -LiteralPath $base -Force){
    if($allowedRoot -cnotcontains $entry.Name -or ($entry.Attributes -band [IO.FileAttributes]::ReparsePoint)){throw 'El paquete contiene un componente inesperado o redirigido.'}
    if($entry.PSIsContainer -and $entry.Name -cne 'media-runtime'){throw 'El paquete contiene una carpeta ajena.'}
}
[pscustomobject]@{Package=$base;ExeSha256=(Get-FileHash -LiteralPath $exe -Algorithm SHA256).Hash;AddonSha256=(Get-FileHash -LiteralPath $addon -Algorithm SHA256).Hash;StaticFilesValid=$true}|ConvertTo-Json -Compress
