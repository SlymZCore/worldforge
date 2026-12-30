@echo off
cd /d "%~dp0"
set "PATH=%USERPROFILE%\.llvm-mingw\bin;%USERPROFILE%\.cargo\bin;%PATH%"
start "" "http://127.0.0.1:8787"
if exist "target\release\aethelforge.exe" (
    "target\release\aethelforge.exe"
) else (
    cargo run --release
)
