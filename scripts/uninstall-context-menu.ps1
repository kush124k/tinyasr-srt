# Removes "Generate Subtitles (.srt)" from Windows File Explorer right-click menu (current user).
$ErrorActionPreference = "Stop"

$exts = @(
    ".mkv", ".mp4", ".avi", ".mov", ".webm", ".m4v", ".wmv", ".flv", ".ts", ".m2ts",
    ".mp3", ".wav", ".flac", ".m4a", ".aac", ".ogg", ".opus", ".wma"
)

$removed = 0
foreach ($ext in $exts) {
    $base = "HKCU:\Software\Classes\SystemFileAssociations\$ext\shell\TinyAsrSrt"
    if (Test-Path $base) {
        Remove-Item -Path $base -Recurse -Force
        $removed++
    }
}

$dirBase = "HKCU:\Software\Classes\Directory\shell\TinyAsrSrt"
if (Test-Path $dirBase) {
    Remove-Item -Path $dirBase -Recurse -Force
    $removed++
}

Write-Host "Removed $removed right-click menu entries."
