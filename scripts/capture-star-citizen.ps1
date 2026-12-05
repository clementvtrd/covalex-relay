if (-not ('HaulingCapture' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

public static class HaulingCapture {
    [StructLayout(LayoutKind.Sequential)]
    public struct Point { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)]
    public struct Rect { public int Left, Top, Right, Bottom; }

    [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr window, ref Point point);
    [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr window);
    [DllImport("user32.dll")] public static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr window, uint flags);
}
'@
}

function Get-ObjectiveCaptureBounds([int]$Width, [int]$Height) {
    # Relative bounds of the objectives panel on the contract screen.
    [System.Drawing.Rectangle]::new(
        [int]($Width * 0.62), [int]($Height * 0.28),
        [int]($Width * 0.29), [int]($Height * 0.46)
    )
}

function Get-ContractTitleBounds([int]$Width, [int]$Height) {
    [System.Drawing.Rectangle]::new(
        [int]($Width * 0.348), [int]($Height * 0.172),
        [int]($Width * 0.30), [int]($Height * 0.08)
    )
}

function Get-StarCitizenObjectivesImage {
    param([switch] $Title)
    $game = Get-Process -Name StarCitizen -ErrorAction SilentlyContinue |
        Where-Object { $_.MainWindowHandle -ne [IntPtr]::Zero } |
        Select-Object -First 1
    if (-not $game) { throw 'Fenetre Star Citizen introuvable. Ouvre le contrat dans le mobiGlas.' }

    $window = $game.MainWindowHandle
    $previousDpi = [HaulingCapture]::SetThreadDpiAwarenessContext([IntPtr](-4))
    try {
        $rect = [HaulingCapture+Rect]::new()
        $origin = [HaulingCapture+Point]::new()
        if ([HaulingCapture]::IsIconic($window) -or
            -not [HaulingCapture]::GetClientRect($window, [ref]$rect) -or
            -not [HaulingCapture]::ClientToScreen($window, [ref]$origin) -or
            $rect.Right -le 0 -or $rect.Bottom -le 0) {
            throw 'Garde la fenetre Star Citizen visible pendant la capture.'
        }

        $bounds = if ($Title) { Get-ContractTitleBounds $rect.Right $rect.Bottom } else {
            Get-ObjectiveCaptureBounds $rect.Right $rect.Bottom
        }
        $left = $origin.X + $bounds.Left
        $top = $origin.Y + $bounds.Top
        $width = $bounds.Width
        $height = $bounds.Height
        foreach ($sample in @(@(0.02, 0.02), @(0.98, 0.02), @(0.5, 0.5), @(0.02, 0.98), @(0.98, 0.98))) {
            $point = [HaulingCapture+Point]::new()
            $point.X = $left + [int]($width * $sample[0])
            $point.Y = $top + [int]($height * $sample[1])
            $root = [HaulingCapture]::GetAncestor([HaulingCapture]::WindowFromPoint($point), 2)
            if ($root -ne $window) { throw 'La zone Objectifs principaux est masquee. Remets le jeu au premier plan.' }
        }

        $image = [System.Drawing.Bitmap]::new($width, $height)
        try {
            $graphics = [System.Drawing.Graphics]::FromImage($image)
            try {
                $graphics.CopyFromScreen($left, $top, 0, 0, $image.Size)
            } finally {
                $graphics.Dispose()
            }
        } catch {
            $image.Dispose()
            throw
        }
        return $image
    } finally {
        if ($previousDpi -ne [IntPtr]::Zero) {
            $null = [HaulingCapture]::SetThreadDpiAwarenessContext($previousDpi)
        }
    }
}
