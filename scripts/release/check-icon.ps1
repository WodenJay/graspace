#Requires -Version 7.3
param([Parameter(Mandatory)][string]$Executable)
$ErrorActionPreference = 'Stop'

function Get-IconPixels($path) {
    $icon = [Drawing.Icon]::ExtractIcon((Resolve-Path -LiteralPath $path).Path, 0, 32)
    if (!$icon) { throw "No icon in $path" }
    $stream = [IO.MemoryStream]::new()
    try {
        $bitmap = $icon.ToBitmap()
        $bitmap.Save($stream, [Drawing.Imaging.ImageFormat]::Png)
        [Convert]::ToBase64String($stream.ToArray())
    } finally {
        ${bitmap}?.Dispose()
        $stream.Dispose()
        $icon.Dispose()
    }
}

$expected = Get-IconPixels "$PSScriptRoot/../../icons/graspace.ico"
if ((Get-IconPixels $Executable) -cne $expected) { throw "Wrong icon in $Executable" }
