#!/bin/sh
set -u
umask 077
unset CDPATH
script_dir=$(CDPATH= cd -P "$(dirname "$0")" && pwd) || exit 1
binary=${DEVDISK_BINARY:-"$script_dir/devdisk-manager"}
root=${1:-/Volumes/DevMac/DevDisk}
if [ ! -x "$binary" ]; then printf "%s\n" "未找到程序：$binary" >&2; exit 127; fi
report_dir=$(mktemp -d "${TMPDIR:-/tmp}/DevDisk-Check.XXXXXX") || exit 1
summary="$report_dir/SUMMARY.txt"
failed=0
printf "%s\n" "DevDisk 自动检查" "时间：$(date -u)" "程序：$binary" "根目录：$root" > "$summary"
check() {
    name=$1
    shift
    printf "%s\n" "正在检查：$name"
    if "$binary" "$@" > "$report_dir/$name.txt" 2>&1; then
        printf "%s\n" "COMMAND_OK $name" >> "$summary"
    else
        status=$?
        printf "%s\n" "COMMAND_FAILED $name exit=$status" >> "$summary"
        failed=$((failed + 1))
    fi
}
check version --version
check self-test self-test
check volumes volumes
check ai-links ai-links "$root"
check mcp mcp-scan
printf "%s\n" "" "COMMAND_OK 仅代表命令成功，不代表报告中的全部项目通过。" "查看详情中的 unregistered/missing/skipped 和问题代码。" "NOT_TESTED 实盘中断续传、拔插、休眠及模型/MCP服务。" "只读盘点加临时样例自检，不登记、不迁移、不弹盘。" "报告含本机路径，分享前检查隐私。" "报告目录：$report_dir" >> "$summary"
cat "$summary"
if [ -t 0 ] && [ -t 1 ]; then printf "%s" "按回车关闭"; read -r answer || :; fi
[ "$failed" -eq 0 ]
