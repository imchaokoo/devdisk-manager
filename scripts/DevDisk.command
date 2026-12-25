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
exec ./devdisk-manager menu
