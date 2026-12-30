@echo off
cd /d "%~dp0"
if exist "%USERPROFILE%\.llvm-mingw\bin" set "PATH=%USERPROFILE%\.llvm-mingw\bin;%PATH%"
set "CARGO_EXE=%USERPROFILE%\.cargo\bin\cargo.exe"
if not exist "%CARGO_EXE%" set "CARGO_EXE=cargo"

rem Cargo ne recompile que si le code a change ; sinon il rend la main en moins d'une seconde.
echo WorldForge : verification du code, recompilation si besoin (environ 2 minutes)...
"%CARGO_EXE%" build --release -p world-app
if errorlevel 1 goto echec

start "" "target\release\world-app.exe"
exit /b

:echec
echo.
echo La compilation a echoue : voir l'erreur ci-dessus.
if exist "target\release\world-app.exe" (
    echo La derniere version compilee est lancee, SANS les changements recents.
    start "" "target\release\world-app.exe"
)
pause
exit /b 1
