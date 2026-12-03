@echo off
setlocal

:: Change directory to the project root.
:: %~dp0 is the script's directory, '../..' moves two levels up to the project root.
cd /d "%~dp0..\.."
echo Current working directory is: %cd%

:: The release build: target\release\GameFocus.exe.
cargo build --release --locked
if %errorlevel% neq 0 (
    echo ERROR: cargo build failed with error code %errorlevel%.
    exit /b %errorlevel%
)
set "BUILT_EXE=target\release\GameFocus.exe"

:: The license notices of the crates in the build (cargo install cargo-about --locked --features cli).
if not exist "build" mkdir "build"
cargo about generate --locked about.hbs -o "build\THIRD-PARTY.html"
if %errorlevel% neq 0 (
    echo ERROR: cargo about failed with error code %errorlevel% - is cargo-about installed?
    exit /b %errorlevel%
)

:: The icon build.rs wrote for the exe, for the installer: the newest one among the build script's outputs.
set "ICON="
for /f "usebackq delims=" %%i in (`powershell -NoProfile -Command "(Get-ChildItem 'target\release\build' -Recurse -Filter GameFocus.ico | Sort-Object LastWriteTime -Descending | Select-Object -First 1).FullName"`) do set "ICON=%%i"
if not defined ICON (
    echo ERROR: the icon of the build was not found.
    exit /b 1
)
copy /y "%ICON%" "build\GameFocus.ico" >nul

:: Inno Setup 7: from PATH, installed for all users or for the current user (CI runners).
set "ISCC_EXE="
for /f "delims=" %%i in ('where ISCC.exe 2^>nul') do if not defined ISCC_EXE set "ISCC_EXE=%%i"
for %%d in ("%ProgramFiles%\Inno Setup" "%LOCALAPPDATA%\Programs\Inno Setup") do (
    if not defined ISCC_EXE if exist "%%~d\ISCC.exe" set "ISCC_EXE=%%~d\ISCC.exe"
)
if not defined ISCC_EXE (
    echo ERROR: Inno Setup 7 not found, get it from https://jrsoftware.org/isdl.php
    exit /b 1
)
echo Inno Setup: %ISCC_EXE%

:: The version is read back from the executable's properties, the way the installer script does.
set "APP_VERSION="
for /f "usebackq delims=" %%v in (`powershell -NoProfile -Command "$v = (Get-Item '%BUILT_EXE%').VersionInfo; '{0}.{1}.{2}' -f $v.FileMajorPart, $v.FileMinorPart, $v.FileBuildPart"`) do set "APP_VERSION=%%v"
echo App version: %APP_VERSION%

:: Installer: build\GameFocus-<version>-setup.exe.
"%ISCC_EXE%" /Q "infrastructure\inno\GameFocus.iss"
if %errorlevel% neq 0 (
    echo.
    echo ERROR: Inno Setup failed with error code %errorlevel%.
    exit /b %errorlevel%
)

echo.
echo Script finished successfully: build\GameFocus-%APP_VERSION%-setup.exe.

endlocal
