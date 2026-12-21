@echo off
setlocal
if not defined VSCMD_VER (
    for /F "tokens=*" %%a in ('"%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath') do set "VSROOT=%%a"
)
if not defined VSCMD_VER call "%VSROOT%\Common7\Tools\VsDevCmd.bat" -no_logo -arch=x64 -host_arch=x64 || exit /b 1
if "%~1"=="" exit /b 1
if not exist "%~1" mkdir "%~1"
pushd "%~1" || exit /b 1
midl /nologo /target NT100 /env x64 /h Handoff.h /proxy Handoff_p.c /dlldata dlldata.c /iid Handoff_i.c "%~dp0Handoff.idl" || exit /b 1
cl /nologo /MT /O2 /c /D_WIN32_WINNT=0x0A00 /DWIN32 /D_WIN64 Handoff_i.c Handoff_p.c dlldata.c || exit /b 1
cl /nologo /MT /O2 /guard:cf /std:c++20 /utf-8 /W4 /WX /EHsc /I. /LD /D_WIN32_WINNT=0x0A00 "%~dp0receiver.cpp" Handoff_p.obj dlldata.obj Handoff_i.obj ole32.lib oleaut32.lib rpcrt4.lib uuid.lib /link /guard:cf /out:luma-handoff.dll || exit /b 1
popd

