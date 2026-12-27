#!/bin/sh
set -eu
unset CDPATH
cd -P "$(dirname "$0")"
if ! command -v python3 >/dev/null 2>&1; then
    printf "%s\n" "更新需要 Python 3.9+；也可手动下载新版。"
    exit 1
fi
python3 ./update.py --install
