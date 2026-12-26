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
printf '%s\n' '正在监听开发盘。输入 y 确认启用，按 Ctrl+C 退出监听。'
exec ./devdisk-manager watch
