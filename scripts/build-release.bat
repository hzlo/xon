@echo off
setlocal enabledelayedexpansion
chcp 65001 >nul

set "ROOT=%~dp0.."
pushd "%ROOT%"

echo [1/3] Running workspace tests...
cargo test --workspace
if errorlevel 1 goto :fail

echo [2/3] Building release binaries (xon + xon-mcp)...
cargo build --release -p xon-app -p xon-mcp
if errorlevel 1 goto :fail

echo [3/3] Packaging portable release...
set "OUT_DIR=%ROOT%\dist\xon-portable"
set "ZIP_PATH=%ROOT%\dist\xon-portable-windows-x64.zip"

if exist "%OUT_DIR%" rmdir /s /q "%OUT_DIR%"
mkdir "%OUT_DIR%"
if not exist "%ROOT%\dist" mkdir "%ROOT%\dist"

copy /y "%ROOT%\target\release\xon.exe" "%OUT_DIR%\xon.exe" >nul
if errorlevel 1 goto :fail
copy /y "%ROOT%\target\release\xon-mcp.exe" "%OUT_DIR%\xon-mcp.exe" >nul
if errorlevel 1 goto :fail

if exist "%ZIP_PATH%" del /f /q "%ZIP_PATH%"
powershell -NoProfile -Command "Compress-Archive -Path '%OUT_DIR%\*' -DestinationPath '%ZIP_PATH%' -Force"
if errorlevel 1 goto :fail

echo.
echo Build succeeded:
echo   Folder: %OUT_DIR%
echo   Zip:    %ZIP_PATH%
popd
pause
exit /b 0

:fail
echo.
echo Build failed!
popd
pause
exit /b 1
