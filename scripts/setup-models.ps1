# Installs the speech model and voice detector FreeVoice needs into %LOCALAPPDATA%\FreeVoice\models.
# Until the in-app downloader exists (T06). Re-running is safe: present files are skipped.
#   powershell -ExecutionPolicy Bypass -File scripts\setup-models.ps1
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$modelId = 'parakeet-tdt-0.6b-v2-int8'
$archive = 'sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8'
$release = 'https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models'
$dest = Join-Path $env:LOCALAPPDATA 'FreeVoice\models'
$modelDir = Join-Path $dest $modelId
New-Item -ItemType Directory -Force $dest | Out-Null

# 1. Speech model: copy from the bench folder if it was downloaded there, else download (~650 MB).
if (Test-Path (Join-Path $modelDir 'tokens.txt')) {
    Write-Host "Speech model already installed: $modelDir"
} else {
    $bench = Join-Path $PSScriptRoot "..\bench\models\$archive"
    if (Test-Path (Join-Path $bench 'tokens.txt')) {
        Write-Host "Copying speech model from $bench"
        New-Item -ItemType Directory -Force $modelDir | Out-Null
        Get-ChildItem $bench -File | Where-Object { $_.Extension -in '.onnx', '.txt' } |
            Copy-Item -Destination $modelDir
    } else {
        $tmp = Join-Path $env:TEMP "$archive.tar.bz2"
        Write-Host "Downloading speech model (~650 MB)..."
        Invoke-WebRequest "$release/$archive.tar.bz2" -OutFile $tmp
        tar -xjf $tmp -C $dest
        Move-Item (Join-Path $dest $archive) $modelDir
        Remove-Item $tmp
    }
}

# 2. Voice activity detector (~2 MB).
$vad = Join-Path $dest 'silero_vad.onnx'
if (Test-Path $vad) {
    Write-Host "Voice detector already installed: $vad"
} else {
    Write-Host 'Downloading voice detector...'
    Invoke-WebRequest "$release/silero_vad.onnx" -OutFile $vad
}

Get-ChildItem $modelDir, $vad | Select-Object Name, @{ n = 'MB'; e = { [math]::Round($_.Length / 1MB, 1) } } |
    Format-Table -AutoSize
Write-Host 'Done.'
