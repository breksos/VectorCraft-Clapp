# Draws the clapp's icon and banner (assets/icon.png, assets/banner.png). Run it again after changing the drawing.
Add-Type -AssemblyName System.Drawing
$assets = Join-Path $PSScriptRoot 'assets'
[void][IO.Directory]::CreateDirectory($assets)

function New-Color([string]$hex, [int]$alpha = 255) { [Drawing.Color]::FromArgb($alpha, [Drawing.ColorTranslator]::FromHtml($hex)) }
function New-Point([single]$x, [single]$y) { New-Object Drawing.PointF $x, $y }

function New-RoundRect([single]$x, [single]$y, [single]$w, [single]$h, [single]$r) {
    $p = New-Object Drawing.Drawing2D.GraphicsPath
    $d = 2 * $r
    $p.AddArc($x, $y, $d, $d, 180, 90); $p.AddArc($x + $w - $d, $y, $d, $d, 270, 90)
    $p.AddArc($x + $w - $d, $y + $h - $d, $d, $d, 0, 90); $p.AddArc($x, $y + $h - $d, $d, $d, 90, 90)
    $p.CloseFigure(); , $p
}

function Add-Shape($g, $path, $color) { $b = New-Object Drawing.SolidBrush $color; $g.FillPath($b, $path); $b.Dispose(); $path.Dispose() }

function New-Pen($color, [single]$width) {
    $pen = New-Object Drawing.Pen $color, $width
    $pen.StartCap = 'Round'; $pen.EndCap = 'Round'; $pen.LineJoin = 'Round'
    , $pen
}

# A curve with its anchor points and one anchor's handles, in a box 640 x 520 units, at scale $s from the origin.
function Add-Curve($g, [single]$s, [bool]$handles) {
    function At($x, $y) { New-Point ($x * $s) ($y * $s) }
    $shadow = New-Pen (New-Color '#3A0E2A' 60) (58 * $s)
    $g.TranslateTransform(0, 16 * $s)
    $g.DrawBezier($shadow, (At 40 440), (At 40 210), (At 180 120), (At 320 260))
    $g.DrawBezier($shadow, (At 320 260), (At 460 400), (At 600 310), (At 600 80))
    $g.TranslateTransform(0, -16 * $s)
    $shadow.Dispose()
    $line = New-Pen (New-Color '#FFFFFF') (50 * $s)
    $g.DrawBezier($line, (At 40 440), (At 40 210), (At 180 120), (At 320 260))
    $g.DrawBezier($line, (At 320 260), (At 460 400), (At 600 310), (At 600 80))
    $line.Dispose()
    if ($handles) {
        $arm = New-Pen (New-Color '#FFE08A') (16 * $s)
        $g.DrawLine($arm, (At 180 120), (At 460 400))
        $arm.Dispose()
        foreach ($end in @(180, 120), @(460, 400)) {
            $dot = New-Object Drawing.Drawing2D.GraphicsPath
            $dot.AddEllipse(($end[0] - 36) * $s, ($end[1] - 36) * $s, 72 * $s, 72 * $s)
            Add-Shape $g $dot (New-Color '#FFD23F')
        }
    }
    foreach ($anchor in @(40, 440), @(320, 260), @(600, 80)) {
        Add-Shape $g (New-RoundRect (($anchor[0] - 46) * $s) (($anchor[1] - 46) * $s) (92 * $s) (92 * $s) (14 * $s)) (New-Color '#FFFFFF')
        Add-Shape $g (New-RoundRect (($anchor[0] - 24) * $s) (($anchor[1] - 24) * $s) (48 * $s) (48 * $s) (7 * $s)) (New-Color '#8A1C5C')
    }
}

function New-Canvas([int]$w, [int]$h) {
    $bmp = New-Object Drawing.Bitmap $w, $h
    $g = [Drawing.Graphics]::FromImage($bmp)
    $g.SmoothingMode = 'AntiAlias'; $g.PixelOffsetMode = 'HighQuality'
    $bmp, $g
}

# The icon: a full-bleed tile with the corner radius of clappkit's icon rules.
$bmp, $g = New-Canvas 1024 1024
$back = New-RoundRect 0 0 1024 1024 230
$fill = New-Object Drawing.Drawing2D.LinearGradientBrush (New-Object Drawing.Point 0, 0), (New-Object Drawing.Point 1024, 1024), (New-Color '#FF8A3D'), (New-Color '#8A1C5C')
$g.FillPath($fill, $back)
$g.TranslateTransform(160, 232); Add-Curve $g 1.1 $true
$g.Dispose(); $bmp.Save((Join-Path $assets 'icon.png')); $bmp.Dispose()

# The banner: quiet on the left, where the launcher writes the name; shapes and a curve on the right.
$bmp, $g = New-Canvas 3440 512
$fill = New-Object Drawing.Drawing2D.LinearGradientBrush (New-Object Drawing.Point 0, 0), (New-Object Drawing.Point 3500, 0), (New-Color '#4A0E3A'), (New-Color '#FF8A3D')
$g.FillRectangle($fill, 0, 0, 3440, 512)
$circle = New-Object Drawing.Drawing2D.GraphicsPath; $circle.AddEllipse(1520, 90, 330, 330); Add-Shape $g $circle (New-Color '#FFD23F' 235)
Add-Shape $g (New-RoundRect 1740 210 300 230 34) (New-Color '#FFFFFF' 80)
$star = New-Object Drawing.Drawing2D.GraphicsPath
$points = foreach ($i in 0..9) { $r = if ($i % 2) { 82 } else { 190 }; $a = ($i * 36 - 90) * [Math]::PI / 180; New-Point (3150 + $r * [Math]::Cos($a)) (262 + $r * [Math]::Sin($a)) }
$star.AddPolygon([Drawing.PointF[]]$points); Add-Shape $g $star (New-Color '#FFFFFF' 70)
$g.TranslateTransform(2160, 48); Add-Curve $g 0.82 $true
$g.ResetTransform()
$g.Dispose(); $bmp.Save((Join-Path $assets 'banner.png')); $bmp.Dispose()
