@echo off
rem The PC's Flutter for the app's Windows build (README here): copied to
rem %USERPROFILE%\camstead-app-release\ by ship.sh, run as `flutter.cmd <flutter arguments>`
rem from anywhere. Only this window changes: the SDK (setup.ps1) and its pub cache live in
rem this folder (owner OK 2026-10-26); the PC's other Flutter installs on PATH are bypassed.
rem It runs in src\app unless CAMSTEAD_APP_DIR names another folder.
setlocal
set HERE=%USERPROFILE%\camstead-app-release
set PUB_CACHE=%HERE%\pub-cache
set FLUTTER_SUPPRESS_ANALYTICS=true
rem flutter.bat needs git on PATH (it reads the SDK's own revision).
set PATH=%HERE%\flutter\bin;%HERE%\nasm;%PATH%
if exist "C:\Program Files\Git\cmd\git.exe" set PATH=%HERE%\flutter\bin;C:\Program Files\Git\cmd;%PATH%
if "%CAMSTEAD_APP_DIR%"=="" set CAMSTEAD_APP_DIR=%HERE%\src\app
cd /d %CAMSTEAD_APP_DIR% || (echo flutter-exit=1 & exit /b 1)
call "%HERE%\flutter\bin\flutter.bat" %*
set CODE=%ERRORLEVEL%
echo flutter-exit=%CODE%
exit /b %CODE%
