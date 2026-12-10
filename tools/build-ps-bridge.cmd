@echo off
setlocal
rem Run from an ASCII subst drive mapped to the source root; see PS_DEVELOPMENT.md.
if not exist X:\native\ps_bridge\CMakeLists.txt exit /b 2
call "E:\Program Files\Microsoft Visual Studio\18\Community\VC\Auxiliary\Build\vcvars64.bat" >nul
if errorlevel 1 exit /b %errorlevel%
set VCPKG_ROOT=X:\target\vcpkg-source
set VCPKG_COMMAND=X:\target\vcpkg-source\vcpkg.exe
set CMAKE_EXE=E:\Program Files\Microsoft Visual Studio\18\Community\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin\cmake.exe
set NINJA_EXE=E:\Program Files\Microsoft Visual Studio\18\Community\Common7\IDE\CommonExtensions\Microsoft\CMake\Ninja\ninja.exe
"%CMAKE_EXE%" -S X:\native\ps_bridge -B X:\target\ps-bridge -G Ninja -DCMAKE_MAKE_PROGRAM="%NINJA_EXE%" -DCMAKE_TOOLCHAIN_FILE=X:\target\vcpkg-source\scripts\buildsystems\vcpkg.cmake -DVCPKG_TARGET_TRIPLET=x64-windows-static-md-release -DCMAKE_BUILD_TYPE=Release > X:\target\ps-bridge-build.log 2>&1
if errorlevel 1 exit /b %errorlevel%
"%NINJA_EXE%" -C X:\target\ps-bridge --quiet xsp_ps -j6 >> X:\target\ps-bridge-build.log 2>&1
exit /b %errorlevel%
