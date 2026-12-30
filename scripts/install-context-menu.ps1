# Adds "Generate Subtitles (.srt)" to Windows File Explorer right-click menu (current user, no admin required).
$ErrorActionPreference = "Stop"

$exe = Join-Path $env:LOCALAPPDATA "tinyasr-srt\bin\tinyasr-srt.exe"
if (-not (Test-Path $exe)) {
    throw "tinyasr-srt.exe not found at $exe. Build and install it first."
}

$label = "Generate Subtitles (.srt)"
$exts = @(
    ".mkv", ".mp4", ".avi", ".mov", ".webm", ".m4v", ".wmv", ".flv", ".ts", ".m2ts",
    ".mp3", ".wav", ".flac", ".m4a", ".aac", ".ogg", ".opus", ".wma"
)

foreach ($ext in $exts) {
    $base = "HKCU:\Software\Classes\SystemFileAssociations\$ext\shell\TinyAsrSrt"
    $cmd  = "$base\command"
    New-Item -Path $cmd -Force | Out-Null
    Set-ItemProperty -Path $base -Name "(Default)" -Value $label
    Set-ItemProperty -Path $base -Name "Icon" -Value "`"$exe`",0"
    Set-ItemProperty -Path $cmd  -Name "(Default)" -Value "`"$exe`" --pause `"%1`""
}

# Also allow right-clicking a folder to batch-subtitle every media file inside it
$dirBase = "HKCU:\Software\Classes\Directory\shell\TinyAsrSrt"
$dirCmd  = "$dirBase\command"
New-Item -Path $dirCmd -Force | Out-Null
Set-ItemProperty -Path $dirBase -Name "(Default)" -Value $label
Set-ItemProperty -Path $dirBase -Name "Icon" -Value "`"$exe`",0"
Set-ItemProperty -Path $dirCmd  -Name "(Default)" -Value "`"$exe`" --pause `"%1`""

Write-Host "Installed right-click menu '$label' for $($exts.Count) media formats + folders."
Write-Host "To remove later, run: .\scripts\uninstall-context-menu.ps1"
