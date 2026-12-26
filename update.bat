@echo off
setlocal
cd /d "%~dp0"
title すいすい アップデート
echo.
echo  [1/3] 新しいコードを確認しています
if exist .git (
  git pull --ff-only
  if errorlevel 1 goto nopull
) else (
  echo        GitHubとつながっていないので、このフォルダーの中身で作ります
)
echo.
echo  [2/3] 作っています（すいすいは動いたままで大丈夫です。初回は数分かかります）
cargo build --release --locked --target-dir build
if errorlevel 1 goto nobuild
echo.
echo  [3/3] 入れ替えています
set "TO=%LOCALAPPDATA%\Programs\Suisui"
if not exist "%TO%" mkdir "%TO%"
if exist "%TO%\suisui-old.exe" del /q "%TO%\suisui-old.exe" >nul 2>nul
if exist "%TO%\suisui-old.exe" goto running
if exist "%TO%\suisui.exe" move /y "%TO%\suisui.exe" "%TO%\suisui-old.exe" >nul
if exist "%TO%\suisui.exe" goto nocopy
copy /y "build\release\suisui.exe" "%TO%\suisui.exe" >nul
if errorlevel 1 goto nocopy
copy /y restore.bat "%TO%\restore.bat" >nul
start "" "%TO%\suisui.exe" --updated
echo.
echo  できました。新しいすいすいを開きます。前から開いている窓は閉じてください。
timeout /t 6 >nul
exit /b 0

:nopull
echo.
echo  新しいコードを取ってこられませんでした。何も変えていません。
pause
exit /b 1
:nobuild
echo.
echo  うまく作れませんでした。今のすいすいは、そのまま使えます。
echo  この画面の内容をClaudeに送ってください。
pause
exit /b 1
:running
echo.
echo  前の版のすいすいがまだ開いています。すべての窓を閉じてから、もう一度試してください。
pause
exit /b 1
:nocopy
echo.
echo  入れ替えられませんでした。前の版に戻します。
if not exist "%TO%\suisui.exe" if exist "%TO%\suisui-old.exe" move /y "%TO%\suisui-old.exe" "%TO%\suisui.exe" >nul
pause
exit /b 1
