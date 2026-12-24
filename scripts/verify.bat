@echo off
chcp 65001 >nul
setlocal
set "PS1=%~dp0verify.ps1"
echo === Verify OpenIDEA Embedded (tests, build, package, page, Agent smoke) ===
where pwsh >nul 2>nul
if %errorlevel%==0 (
  pwsh -NoProfile -ExecutionPolicy Bypass -File "%PS1%" %*
) else (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%PS1%" %*
)
set "RC=%ERRORLEVEL%"
echo.
if not "%RC%"=="0" echo VERIFY FAILED with exit code %RC%.
pause
exit /b %RC%
