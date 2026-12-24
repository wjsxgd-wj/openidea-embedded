@echo off
chcp 65001 >nul
setlocal
set "PS1=%~dp0update-local.ps1"
echo === Update Agent + linked plugin (IDE already closed; do not stop/start) ===
where pwsh >nul 2>nul
if %errorlevel%==0 (
  pwsh -NoProfile -ExecutionPolicy Bypass -File "%PS1%" -NoStop -NoStart %*
) else (
  powershell -NoProfile -ExecutionPolicy Bypass -File "%PS1%" -NoStop -NoStart %*
)
set "RC=%ERRORLEVEL%"
echo.
if not "%RC%"=="0" echo FAILED with exit code %RC%.
pause
exit /b %RC%
