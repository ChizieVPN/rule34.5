@echo off
setlocal
chcp 65001 >nul
cd /d "%~dp0"
title rule34.5 setup

set "RUN=0"
if "%~1"=="--run" set "RUN=1"

echo ==^> rule34.5: install
where cargo >nul 2>&1
if errorlevel 1 (
    echo ==^> Rust not found, installing via rustup...
    powershell -NoProfile -ExecutionPolicy Bypass -Command "Invoke-WebRequest -Uri https://win.rustup.rs/x86_64 -OutFile '%TEMP%\rustup-init.exe'"
    if errorlevel 1 goto :fail
    "%TEMP%\rustup-init.exe" -y --default-toolchain stable
    if errorlevel 1 goto :fail
    set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
)

echo ==^> Building release ^(first time may take several minutes^)...
call cargo build --release
if errorlevel 1 goto :fail

set "INSTALL_DIR=%LOCALAPPDATA%\Programs\rule34-5"
if not exist "%INSTALL_DIR%" mkdir "%INSTALL_DIR%"
copy /Y "target\release\rule34-5.exe" "%INSTALL_DIR%\rule34-5.exe" >nul
if errorlevel 1 goto :fail
echo ==^> Installed: %INSTALL_DIR%\rule34-5.exe

echo ==^> Creating Desktop and Start-menu shortcuts...
powershell -NoProfile -ExecutionPolicy Bypass -Command "$ws = New-Object -ComObject WScript.Shell; $desktop = [Environment]::GetFolderPath('Desktop'); $s = $ws.CreateShortcut((Join-Path $desktop 'rule34.5.lnk')); $s.TargetPath = '%INSTALL_DIR%\rule34-5.exe'; $s.WorkingDirectory = '%INSTALL_DIR%'; $s.Description = 'rule34.5 - fast local Rule34 client'; $s.Save(); $programs = Join-Path ([Environment]::GetFolderPath('StartMenu')) 'Programs\rule34-5'; New-Item -ItemType Directory -Force -Path $programs | Out-Null; $s2 = $ws.CreateShortcut((Join-Path $programs 'rule34.5.lnk')); $s2.TargetPath = '%INSTALL_DIR%\rule34-5.exe'; $s2.WorkingDirectory = '%INSTALL_DIR%'; $s2.Description = 'rule34.5 - fast local Rule34 client'; $s2.Save();"

echo.
echo Done! Run: "%INSTALL_DIR%\rule34-5.exe"  or use the Desktop shortcut "rule34.5".
echo.

if "%RUN%"=="1" (
    start "" "%INSTALL_DIR%\rule34-5.exe"
    exit /b 0
)
pause
exit /b 0

:fail
echo.
echo ERROR: installation failed. See messages above.
echo If Rust was just installed, close and reopen this terminal and run setup.bat again.
pause
exit /b 1
