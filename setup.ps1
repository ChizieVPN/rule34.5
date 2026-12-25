# rule34.5 — установщик для Windows (PowerShell).
# Запуск:  powershell -ExecutionPolicy Bypass -File .\setup.ps1 -Run
param([switch]$Run)

$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

Write-Host "==> rule34.5: установка"

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    Write-Host "==> Rust не найден, устанавливаю через rustup..."
    $installer = Join-Path $env:TEMP 'rustup-init.exe'
    Invoke-WebRequest -Uri 'https://win.rustup.rs/x86_64' -OutFile $installer
    & $installer -y --default-toolchain stable
    $env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
}

Write-Host "==> Собираю release (первый раз может занять несколько минут)..."
cargo build --release
if ($LASTEXITCODE -ne 0) { throw "cargo build failed with exit code $LASTEXITCODE" }

$installDir = Join-Path $env:LOCALAPPDATA 'Programs\rule34-5'
New-Item -ItemType Directory -Force -Path $installDir | Out-Null
$exe = Join-Path $installDir 'rule34-5.exe'
Copy-Item 'target\release\rule34-5.exe' $exe -Force
Write-Host "==> Установлено: $exe"

Write-Host "==> Создаю ярлыки на рабочем столе и в меню «Пуск»..."
$ws = New-Object -ComObject WScript.Shell
foreach ($folder in @(
    [Environment]::GetFolderPath('Desktop'),
    (Join-Path ([Environment]::GetFolderPath('StartMenu')) 'Programs\rule34-5')
)) {
    New-Item -ItemType Directory -Force -Path $folder | Out-Null
    $shortcut = $ws.CreateShortcut((Join-Path $folder 'rule34.5.lnk'))
    $shortcut.TargetPath = $exe
    $shortcut.WorkingDirectory = $installDir
    $shortcut.Description = 'rule34.5 — быстрый локальный клиент Rule34'
    $shortcut.Save()
}

Write-Host ""
Write-Host "Готово! Запуск: $exe или ярлык «rule34.5» на рабочем столе."

if ($Run) {
    Start-Process $exe
}
