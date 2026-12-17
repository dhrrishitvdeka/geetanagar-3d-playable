@echo off
cd /d "%~dp0"
if exist "geetanagar-3d.exe" (
    start "" "geetanagar-3d.exe"
) else (
    cargo run --release -p geet-app
)
