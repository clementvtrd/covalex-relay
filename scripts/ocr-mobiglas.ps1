[CmdletBinding()]
param(
    [string] $Image,
    [int[]] $Crop,
    [string] $Mission,
    [string] $Journal,
    [string] $Executable,
    [switch] $Appliquer,
    [switch] $PourInterface,
    [switch] $CapturerJeu,
    [switch] $Acceptation
)

$ErrorActionPreference = 'Stop'
if ($Mission -and -not $PourInterface -and -not $Journal) {
    throw 'Indique le chemin de Game.log avec -Journal pour comparer un contrat.'
}
Add-Type -AssemblyName System.Drawing, System.Windows.Forms, System.Runtime.WindowsRuntime
$null = [Windows.Graphics.Imaging.BitmapDecoder, Windows.Graphics.Imaging, ContentType = WindowsRuntime]
$null = [Windows.Graphics.Imaging.SoftwareBitmap, Windows.Graphics.Imaging, ContentType = WindowsRuntime]
$null = [Windows.Globalization.Language, Windows.Globalization, ContentType = WindowsRuntime]
$null = [Windows.Media.Ocr.OcrEngine, Windows.Foundation, ContentType = WindowsRuntime]
$null = [Windows.Media.Ocr.OcrResult, Windows.Foundation, ContentType = WindowsRuntime]

function Wait-WinRt($Operation, [type] $ResultType) {
    $task = $toTask.MakeGenericMethod($ResultType).Invoke($null, @($Operation))
    $task.GetAwaiter().GetResult()
}

$toTask = [System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and $_.GetGenericArguments().Length -eq 1 -and
    $_.GetParameters().Length -eq 1 -and $_.GetParameters()[0].ParameterType.Name -like 'IAsyncOperation*'
} | Select-Object -First 1

$language = [Windows.Globalization.Language]::new('fr-FR')
$engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromLanguage($language)
if ($null -eq $engine) {
    $engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromUserProfileLanguages()
}
if ($null -eq $engine) {
    foreach ($available in [Windows.Media.Ocr.OcrEngine]::AvailableRecognizerLanguages) {
        $engine = [Windows.Media.Ocr.OcrEngine]::TryCreateFromLanguage($available)
        if ($engine) { break }
    }
}
if ($null -eq $engine) { throw 'Aucune langue OCR Windows disponible.' }

function Read-MobiGlasBitmap($Bitmap) {
    $limit = [Windows.Media.Ocr.OcrEngine]::MaxImageDimension
    if ($Bitmap.Width -gt $limit -or $Bitmap.Height -gt $limit) {
        throw 'Recadre la capture sur le panneau Objectifs principaux.'
    }
    $png = [IO.MemoryStream]::new()
    $stream = $null
    $software = $null
    try {
        $Bitmap.Save($png, [System.Drawing.Imaging.ImageFormat]::Png)
        $png.Position = 0
        $stream = [System.IO.WindowsRuntimeStreamExtensions]::AsRandomAccessStream($png)
        $decoder = Wait-WinRt ([Windows.Graphics.Imaging.BitmapDecoder]::CreateAsync($stream)) ([Windows.Graphics.Imaging.BitmapDecoder])
        $software = Wait-WinRt ($decoder.GetSoftwareBitmapAsync()) ([Windows.Graphics.Imaging.SoftwareBitmap])
        $result = Wait-WinRt ($engine.RecognizeAsync($software)) ([Windows.Media.Ocr.OcrResult])
        ($result.Lines | ForEach-Object Text) -join "`n"
    } finally {
        if ($software) { $software.Dispose() }
        if ($stream) { $stream.Dispose() }
        $png.Dispose()
    }
}

if ($CapturerJeu) {
    . (Join-Path $PSScriptRoot 'capture-star-citizen.ps1')
}
$source = if ($Image) {
    [System.Drawing.Bitmap]::new((Resolve-Path -LiteralPath $Image).Path)
} elseif ($CapturerJeu) {
    try {
        Get-StarCitizenObjectivesImage
    } catch {
        if (-not $PourInterface) { throw }
        [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
        "error`t$($_.Exception.Message)"
        return
    }
} else {
    [System.Windows.Forms.Clipboard]::GetImage()
}
if ($null -eq $source) { throw 'Copie une capture des objectifs dans le presse-papiers.' }

$bitmap = $null
$titleBitmap = $null
$title = ''
try {
    if ($Acceptation) {
        if ($Image) {
            $titleBounds = Get-ContractTitleBounds $source.Width $source.Height
            $titleBitmap = ([System.Drawing.Bitmap]$source).Clone($titleBounds, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
        } else {
            $titleBitmap = Get-StarCitizenObjectivesImage -Title
        }
    }
    if ($Crop) {
        if ($Crop.Count -ne 4 -or $Crop[0] -lt 0 -or $Crop[1] -lt 0 -or
            $Crop[2] -lt 1 -or $Crop[3] -lt 1 -or $Crop[0] + $Crop[2] -gt $source.Width -or
            $Crop[1] + $Crop[3] -gt $source.Height) {
            throw 'Crop attend x,y,largeur,hauteur dans les limites de la capture.'
        }
        $rectangle = [System.Drawing.Rectangle]::new($Crop[0], $Crop[1], $Crop[2], $Crop[3])
        $bitmap = ([System.Drawing.Bitmap]$source).Clone($rectangle, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    } elseif ($CapturerJeu -and $Image) {
        $rectangle = Get-ObjectiveCaptureBounds $source.Width $source.Height
        $bitmap = ([System.Drawing.Bitmap]$source).Clone($rectangle, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    } else {
        $bitmap = [System.Drawing.Bitmap]::new($source)
    }

    $text = (Read-MobiGlasBitmap $bitmap) -replace '\b((?:ARC|CRU|HUR|MIC)-L)[Il]\b', '${1}1'
    if ($titleBitmap) {
        $title = (Read-MobiGlasBitmap $titleBitmap) -replace '\s+', ' '
    }
} finally {
    if ($titleBitmap) { $titleBitmap.Dispose() }
    if ($bitmap) { $bitmap.Dispose() }
    $source.Dispose()
}
if ($CapturerJeu -and $text -notmatch '(?i)\b(?:objectifs\s+principaux|(?:main|primary)\s+objectives)\b') {
    if ($PourInterface) {
        [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
        "error`tOuvre Objectifs principaux dans le mobiGlas ou utilise la capture manuelle."
        return
    }
    throw 'Objectifs principaux introuvable dans la capture du jeu.'
}

$observations = @(
    foreach ($match in [regex]::Matches($text, '(?i)\b(?:allez\s+(?:[a\u00e0\u00e5]\s+)?(?<lieu>[^:]+?)\s+pour\s+r[e\u00e9]cup[e\u00e9]rer|go\s+to\s+(?<lieu>[^:]+?)\s+(?:to|and)\s+(?:collect|retrieve|pick\s+up))\b')) {
        [pscustomobject]@{ Type = 'Retrait'; Lieu = ($match.Groups['lieu'].Value -replace '\s+', ' ').Trim() }
    }
    foreach ($match in [regex]::Matches($text, '(?is)\b(?:livrez|deliver)\s+(?:(?:[a\u00e0\u00e5]|to)\s+)?(?<lieu>[^:]+?)\s*:\s*(?<delivered>\d+)\s*/\s*(?<scu>\d+)\s*SCU(?:\s+(?:de|of)\b)?\s*(?<cargo>.*?)(?=\r?\n[^\r\n]*\b(?:allez|livrez|go\s+to|deliver)\b|\z)')) {
        [pscustomobject]@{
            Type = "D$([char]0x00e9)p$([char]0x00f4)t"
            Lieu = ($match.Groups['lieu'].Value -replace '\s+', ' ').Trim()
            SCU = [int]$match.Groups['scu'].Value
            Delivered = [int]$match.Groups['delivered'].Value
            Cargo = ($match.Groups['cargo'].Value -replace '\s+', ' ').Trim()
        }
    }
)

if ($observations.Count -eq 0) {
    if ($PourInterface) { throw 'Aucun objectif reconnu. Recadre sur Objectifs principaux.' }
    Write-Output $text
    throw 'Aucun objectif reconnu. Recadre la capture sur Objectifs principaux.'
}
if ($PourInterface) {
    [Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
    if ($Acceptation -and $title.Trim()) {
        "title`t$($title.Trim())"
    }
    foreach ($item in $observations) {
        $type = if ($item.Type -eq 'Retrait') { 'pickup' } else { 'dropoff' }
        "$type`t$($item.Lieu)`t$($item.SCU)`t$($item.Cargo)`t$($item.Delivered)"
    }
    return
}
if (-not $Mission) {
    if ($Appliquer) { throw 'Indique le contrat avec -Mission avant de corriger un objectif.' }
    $observations
    return
}

$project = Split-Path -Parent $PSScriptRoot
if (-not $Executable) {
    $Executable = @('covalex-relay.exe', 'target/release/covalex-relay.exe', 'target/verification/release/covalex-relay.exe') |
        ForEach-Object { Get-Item -LiteralPath (Join-Path $project $_) -ErrorAction SilentlyContinue } |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1 -ExpandProperty FullName
}
if (-not $Executable) { throw 'Compile le programme ou indique son chemin avec -Executable.' }

# The Rust CLI writes UTF-8. Match its mission headers and objective rows.
[Console]::OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$lines = & $Executable replay $Journal
if ($LASTEXITCODE -ne 0) { throw 'La relecture du journal a echoue.' }
$known = @{}
$id = $null
foreach ($line in $lines) {
    if ($line -match '^HaulCargo_\S+ \u2014 (\S+)$') {
        $id = $Matches[1]
        if ($id.StartsWith($Mission, [StringComparison]::OrdinalIgnoreCase)) { $known[$id] = @() }
    } elseif ($id -and $known.ContainsKey($id) -and $line -match '^  (\S+) \u2014 (.*?) \u2014 zone \d+ \u2014 \[.*\] \u2014 (\S+)$') {
        $known[$id] += [pscustomobject]@{ Type = $Matches[1]; Lieu = $Matches[2]; Id = $Matches[3] }
    }
}
if ($known.Count -ne 1) { throw 'Le prefixe doit correspondre a un seul contrat dans le journal.' }
$missionId = @($known.Keys)[0]

foreach ($group in $observations | Group-Object Type) {
    $markers = @($known[$missionId] | Where-Object Type -eq $group.Name)
    if ($markers.Count -ne 1 -or $group.Count -ne 1) {
        Write-Warning "Association manuelle requise pour $($group.Name). Aucune correction appliquee."
        $group.Group
        continue
    }
    $marker = $markers[0]
    $name = $group.Group[0].Lieu
    $changed = $marker.Lieu -cne $name
    [pscustomobject]@{
        Type = $marker.Type; Journal = $marker.Lieu; MobiGlas = $name
        Difference = $changed; Objectif = $marker.Id
        SCU = $group.Group[0].SCU; Cargo = $group.Group[0].Cargo
    }
    if ($changed -and $Appliquer) {
        if ((Read-Host "Confirmer le lieu '$name' pour $($marker.Type) [o/N]") -in @('o', 'oui')) {
            $file = $env:STAR_CITIZEN_HAULING_CORRECTIONS
            if (-not $file) { $file = Join-Path $project '.dev/lieux-confirmes.tsv' }
            $file = [IO.Path]::GetFullPath($file)
            New-Item -ItemType Directory -Force (Split-Path -Parent $file) | Out-Null
            $row = "$missionId`t$($marker.Id)`t$name`r`n"
            [IO.File]::AppendAllText($file, $row, [Text.UTF8Encoding]::new($false))
        }
    }
}
