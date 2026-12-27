#!/bin/sh
set -eu
unset CDPATH
cd -P "$(dirname "$0")"
if [ ! -f ./devdisk-manager ]; then
    printf '%s\n' '缺少 devdisk-manager。请完整解压安装包，并保留在同一目录。' >&2
    exit 127
fi
if [ ! -x ./devdisk-manager ]; then
    printf '%s\n' '程序没有执行权限。请核对来源，并从原始 tar.gz 重新解压到本机。' >&2
    exit 126
fi
printf '%s\n' '首次试用建议选 10 无盘自检。程序只用临时样例进行演练。'
printf '%s\n' '菜单 12 可直接查找本机 SDK。选盘后用 11 导入或切换版本。'
printf '%s\n' '菜单 14 只读检查。已分好区请选 15 首次接盘向导，选 16 进行拔插校验。'
if command -v python3 >/dev/null 2>&1 && [ -f ./update.py ]; then
    python3 ./update.py || printf "%s\n" "更新检查未完成，继续启动当前版本。"
fi
exec ./devdisk-manager menu
