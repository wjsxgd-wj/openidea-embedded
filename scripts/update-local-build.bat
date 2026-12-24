@echo off
chcp 65001 >nul
setlocal
set "PS1=%~dp0update-local.ps1"
echo === Build Agent + plugin wasm, then update and restart OpenIDEA ===
where pwsh >nul 2>nul
if %errorlevel%==0 (
  pwsh -NoProfile -ExecutionPolicy Bypass -File "%PS1%" -Build %*
) else (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%PS1%" -Build %*
)
set "RC=%ERRORLEVEL%"
echo.
if not "%RC%"=="0" echo FAILED with exit code %RC%.
pause
exit /b %RC%
