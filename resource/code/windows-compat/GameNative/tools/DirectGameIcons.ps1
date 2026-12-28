function Save-ScaledPng {
    param(
        [Parameter(Mandatory)][System.Drawing.Image]$Source,
        [Parameter(Mandatory)][int]$Size,
        [Parameter(Mandatory)][string]$Destination,
        [switch]$Rounded
    )
    $bitmap = [System.Drawing.Bitmap]::new($Size, $Size, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $clipPath = $null
    try {
        $graphics.Clear([System.Drawing.Color]::Transparent)
        $graphics.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality
        $graphics.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
        $graphics.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
        $graphics.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
        if ($Rounded) {
            $diameter = [single]([Math]::Max(4, [Math]::Round($Size * 0.32)))
            $right = [single]($Size - $diameter)
            $bottom = [single]($Size - $diameter)
            $clipPath = [System.Drawing.Drawing2D.GraphicsPath]::new()
            $clipPath.AddArc(0, 0, $diameter, $diameter, 180, 90)
            $clipPath.AddArc($right, 0, $diameter, $diameter, 270, 90)
            $clipPath.AddArc($right, $bottom, $diameter, $diameter, 0, 90)
            $clipPath.AddArc(0, $bottom, $diameter, $diameter, 90, 90)
            $clipPath.CloseFigure()
            $graphics.SetClip($clipPath)
        }
        $graphics.DrawImage($Source, [System.Drawing.Rectangle]::new(0, 0, $Size, $Size))
        New-Item -ItemType Directory -Force -Path (Split-Path -Parent $Destination) | Out-Null
        $bitmap.Save($Destination, [System.Drawing.Imaging.ImageFormat]::Png)
    } finally {
        if ($null -ne $clipPath) { $clipPath.Dispose() }
        $graphics.Dispose()
        $bitmap.Dispose()
    }
}

function New-GameIconResources {
    param(
        [Parameter(Mandatory)][string]$ExecutablePath,
        [AllowEmptyString()][string]$CustomIconPath,
        [Parameter(Mandatory)][string]$ResourceRoot
    )
    Add-Type -AssemblyName System.Drawing.Common -ErrorAction SilentlyContinue
    $sourceImage = $null
    $sourceIcon = $null
    try {
        if (-not [string]::IsNullOrWhiteSpace($CustomIconPath)) {
            $resolvedIcon = (Resolve-Path -LiteralPath $CustomIconPath).Path
            $iconExtension = [IO.Path]::GetExtension($resolvedIcon)
            if ($iconExtension.Equals('.exe', [StringComparison]::OrdinalIgnoreCase)) {
                $sourceIcon = [System.Drawing.Icon]::ExtractAssociatedIcon($resolvedIcon)
                if ($null -eq $sourceIcon) { throw "The custom EXE does not expose an associated icon: $resolvedIcon" }
                $sourceImage = $sourceIcon.ToBitmap()
            } elseif ($iconExtension.Equals('.ico', [StringComparison]::OrdinalIgnoreCase)) {
                $sourceIcon = [System.Drawing.Icon]::new($resolvedIcon)
                $sourceImage = $sourceIcon.ToBitmap()
            } else {
                $sourceImage = [System.Drawing.Image]::FromFile($resolvedIcon)
            }
        } else {
            $sourceIcon = [System.Drawing.Icon]::ExtractAssociatedIcon($ExecutablePath)
            if ($null -eq $sourceIcon) {
                throw 'The selected EXE does not expose an associated icon. Pass -IconPath explicitly.'
            }
            $sourceImage = $sourceIcon.ToBitmap()
        }

        $master = [System.Drawing.Bitmap]::new(512, 512, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        $masterGraphics = [System.Drawing.Graphics]::FromImage($master)
        try {
            $masterGraphics.Clear([System.Drawing.Color]::Transparent)
            $masterGraphics.CompositingQuality = [System.Drawing.Drawing2D.CompositingQuality]::HighQuality
            $masterGraphics.InterpolationMode = [System.Drawing.Drawing2D.InterpolationMode]::HighQualityBicubic
            $masterGraphics.PixelOffsetMode = [System.Drawing.Drawing2D.PixelOffsetMode]::HighQuality
            $masterGraphics.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
            $scale = [Math]::Min(512.0 / $sourceImage.Width, 512.0 / $sourceImage.Height)
            $width = [int][Math]::Round($sourceImage.Width * $scale)
            $height = [int][Math]::Round($sourceImage.Height * $scale)
            $left = [int][Math]::Floor((512 - $width) / 2)
            $top = [int][Math]::Floor((512 - $height) / 2)
            $masterGraphics.DrawImage($sourceImage, [System.Drawing.Rectangle]::new($left, $top, $width, $height))
        } finally {
            $masterGraphics.Dispose()
        }

        try {
            $sizes = [ordered]@{ mdpi = 48; hdpi = 72; xhdpi = 96; xxhdpi = 144; xxxhdpi = 192 }
            foreach ($density in $sizes.Keys) {
                $directory = Join-Path $ResourceRoot "mipmap-$density"
                Save-ScaledPng -Source $master -Size $sizes[$density] -Destination (Join-Path $directory 'packed_game_icon.png')
                Save-ScaledPng -Source $master -Size $sizes[$density] -Destination (Join-Path $directory 'packed_game_icon_round.png') -Rounded
            }
            $masterPng = Join-Path $ResourceRoot 'packed-game-icon-master.png'
            $master.Save($masterPng, [System.Drawing.Imaging.ImageFormat]::Png)
            return $masterPng
        } finally {
            $master.Dispose()
        }
    } finally {
        if ($null -ne $sourceImage) { $sourceImage.Dispose() }
        if ($null -ne $sourceIcon) { $sourceIcon.Dispose() }
    }
}

