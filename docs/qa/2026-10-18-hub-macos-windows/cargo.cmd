@echo off
rem The PC's cargo for the hub port check (README here): copied to %USERPROFILE%\camstead-hub-port\
rem by ship.sh, run as `cargo.cmd <cargo arguments>` from anywhere. Only this window changes:
rem the toolchain lives in this folder, and the PC's own cargo.exe and
rem rustc.exe (symlinks to rustup.exe) are bypassed, since an SSH session can't start them.
set HERE=%USERPROFILE%\camstead-hub-port
set RUSTUP_HOME=%HERE%\rustup
set CARGO_HOME=%HERE%\cargo
set RUSTUP_AUTO_INSTALL=0
set CARGO_TARGET_DIR=%HERE%\target
set CARGO_INCREMENTAL=0
set TC=%RUSTUP_HOME%\toolchains\1.98.1-x86_64-pc-windows-msvc
set PATH=%TC%\bin;%PATH%
set RUSTC=%TC%\bin\rustc.exe
set RUSTDOC=%TC%\bin\rustdoc.exe
set RUSTUP_TOOLCHAIN=1.98.1-x86_64-pc-windows-msvc
rem CMake 4.1 has no "Visual Studio 18 2026" generator, which the cmake crate picks for VS 2026.
if "%CMAKE_GENERATOR%"=="" set CMAKE_GENERATOR=Visual Studio 17 2022
cd /d %HERE%\src\hub
"%TC%\bin\cargo.exe" %*
echo cargo-exit=%ERRORLEVEL%
