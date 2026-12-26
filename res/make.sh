#!/bin/sh
# app.rc と icon.ico から app.res を作る。マニフェストはWindows側の道具が別に付けるので、ここでは抜く
cd "$(dirname "$0")" && grep -v 'app.manifest' app.rc > /tmp/app-msvc.rc && x86_64-w64-mingw32-windres -c 65001 -I . /tmp/app-msvc.rc -O res -o app.res && rm /tmp/app-msvc.rc
