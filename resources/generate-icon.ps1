# Rebuild the multi-resolution Windows icon from the approved transparent PNG.
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Drawing
$source=Join-Path $PSScriptRoot 'app-icon.png'
$destination=Join-Path $PSScriptRoot 'app.ico'
$sizes=@(16,24,32,48,64,128,256)
$images=New-Object 'System.Collections.Generic.List[byte[]]'
$original=[System.Drawing.Bitmap]::FromFile($source)
try {
    foreach($size in $sizes) {
        $image=New-Object System.Drawing.Bitmap($size,$size,([System.Drawing.Imaging.PixelFormat]::Format32bppArgb))
        $g=[System.Drawing.Graphics]::FromImage($image)
        $ms=New-Object System.IO.MemoryStream
        try {
            $g.Clear([System.Drawing.Color]::Transparent)
            $g.InterpolationMode=[System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
            $g.PixelOffsetMode=[System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
            $g.SmoothingMode=[System.Drawing.Drawing2D.SmoothingMode]::HighQuality
            $g.DrawImage($original,0,0,$size,$size)
            $image.Save($ms,[System.Drawing.Imaging.ImageFormat]::Png)
            $images.Add($ms.ToArray())
        } finally {
            $g.Dispose()
            $ms.Dispose()
            $image.Dispose()
        }
    }
    $stream=[System.IO.File]::Create($destination)
    try {
        $writer=New-Object System.IO.BinaryWriter($stream)
        $writer.Write([uint16]0)
        $writer.Write([uint16]1)
        $writer.Write([uint16]$sizes.Count)
        $position=6+16*$sizes.Count
        for($i=0;$i -lt $sizes.Count;$i++) {
            $n=$sizes[$i]
            $writer.Write([byte]($n%256))
            $writer.Write([byte]($n%256))
            $writer.Write([byte]0)
            $writer.Write([byte]0)
            $writer.Write([uint16]1)
            $writer.Write([uint16]32)
            $writer.Write([uint32]$images[$i].Length)
            $writer.Write([uint32]$position)
            $position+=$images[$i].Length
        }
        foreach($blob in $images){$writer.Write([byte[]]$blob)}
        $writer.Flush()
    } finally {$stream.Dispose()}
} finally {$original.Dispose()}
Write-Host "Created $destination"
