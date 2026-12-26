@echo off
rem すいすいが引き受けた「フォルダーを開く」と Windowsキー+E を、エクスプローラーに返す
rem すいすいが消えていても、これだけで元に戻せる
if exist "%LOCALAPPDATA%\Programs\Suisui\suisui.exe" start "" /wait "%LOCALAPPDATA%\Programs\Suisui\suisui.exe" --give-back
set C=HKCU\Software\Classes
for %%K in (Directory Drive) do (
  reg query "%C%\%%K\shell\open\command" /ve 2>nul | find /i "suisui" >nul && (
    reg delete "%C%\%%K\shell\open" /f >nul
    reg delete "%C%\%%K\shell" /ve /f >nul
  )
)
set W=%C%\CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}
reg query "%W%\shell\opennewwindow\command" /ve 2>nul | find /i "suisui" >nul && reg delete "%W%" /f >nul
echo.
echo  エクスプローラーで開くように戻しました。
if not "%1"=="quiet" pause
