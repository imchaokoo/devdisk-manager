#!/usr/bin/env python3
"""Confirmed macOS binary updates from this repository's published releases."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import urllib.error
import urllib.request
import uuid

REPO = "imchaokoo/devdisk-manager"
ASSET = "devdisk-manager-macos-universal"
LIMIT = 64 * 1024 * 1024


def request(url, limit):
    req = urllib.request.Request(url, headers={"User-Agent": "DevDisk-Updater", "Accept": "application/vnd.github+json"})
    with urllib.request.urlopen(req, timeout=20) as response:
        data = response.read(limit + 1)
    if len(data) > limit:
        raise ValueError("download exceeds size limit")
    return data


def version(text):
    match = re.fullmatch(r"v?(\d+)\.(\d+)\.(\d+)(?:-preview\.(\d+))?", text.strip())
    if not match:
        raise ValueError("unsupported version format")
    a, b, c, preview = match.groups()
    return (int(a), int(b), int(c), preview is None, int(preview or 0))


def select(releases, current):
    candidates = []
    for release in releases:
        if release.get("draft"):
            continue
        try:
            number = version(release["tag_name"])
        except (ValueError, KeyError, TypeError):
            continue
        if number > version(current):
            candidates.append((number, release))
    return max(candidates, key=lambda item: item[0])[1] if candidates else None


def asset_info(release):
    matches = [a for a in release.get("assets", []) if a.get("name") == ASSET]
    if len(matches) != 1:
        raise ValueError("release has no unique macOS update asset")
    asset = matches[0]
    digest = asset.get("digest", "")
    if not re.fullmatch(r"sha256:[0-9a-f]{64}", digest):
        raise ValueError("release asset lacks GitHub SHA-256 digest")
    url = asset.get("browser_download_url", "")
    prefix = "https://github.com/" + REPO + "/releases/download/"
    if not url.startswith(prefix) or not url.endswith("/" + ASSET):
        raise ValueError("unexpected update source")
    if not isinstance(asset.get("size"), int) or not 0 < asset["size"] <= LIMIT:
        raise ValueError("invalid release size")
    return url, digest[7:], asset["size"]


def check_idle(binary):
    result = subprocess.run(["/usr/sbin/lsof", "-t", str(binary)], capture_output=True)
    if result.returncode != 1 or result.stdout.strip():
        raise RuntimeError("请退出所有 DevDisk Manager 实例后更新；无法确认空闲时不会替换。")


def install(binary, payload, digest, expected):
    if hashlib.sha256(payload).hexdigest() != digest:
        raise ValueError("SHA-256 mismatch")
    if binary.is_symlink() or not binary.is_file():
        raise ValueError("expected a real installed executable")
    check_idle(binary)
    fd, name = tempfile.mkstemp(prefix=".devdisk-update-", dir=binary.parent)
    staged = Path(name)
    backup = binary.with_name("devdisk-manager.previous-" + uuid.uuid4().hex)
    try:
        with os.fdopen(fd, "wb") as stream:
            stream.write(payload)
            stream.flush()
            os.fsync(stream.fileno())
        staged.chmod(0o755)
        subprocess.run(["/usr/bin/lipo", str(staged), "-verify_arch", "arm64", "x86_64"], check=True, capture_output=True)
        subprocess.run(["/usr/bin/codesign", "--verify", "--strict", str(staged)], check=True, capture_output=True)
        actual = subprocess.run([str(staged), "--version"], check=True, capture_output=True, text=True, timeout=15).stdout.strip()
        if actual != "devdisk-manager " + expected.lstrip("v"):
            raise ValueError("downloaded version does not match release")
        check_idle(binary)
        shutil.copy2(binary, backup)
        os.replace(staged, binary)
        try:
            result = subprocess.run([str(binary), "--version"], check=True, capture_output=True, text=True, timeout=15)
            if result.stdout.strip() != actual:
                raise ValueError("installed version check failed")
        except BaseException:
            os.replace(backup, binary)
            raise
        return backup
    finally:
        if staged.exists():
            staged.unlink()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--install", action="store_true", help="交互确认后安装")
    args = parser.parse_args()
    if sys.platform != "darwin":
        raise RuntimeError("此更新器目前仅支持 macOS")
    binary = Path(__file__).resolve().parent / "devdisk-manager"
    if binary.is_symlink():
        raise RuntimeError("不更新符号链接程序")
    current = subprocess.run([str(binary), "--version"], check=True, capture_output=True, text=True, timeout=15).stdout.strip().removeprefix("devdisk-manager ")
    version(current)
    releases = json.loads(request("https://api.github.com/repos/" + REPO + "/releases?per_page=30", 2 * 1024 * 1024))
    if not isinstance(releases, list):
        raise ValueError("invalid release response")
    release = select(releases, current)
    if release is None:
        print("当前版本 " + current + "；没有可用的更高版本 Release。")
        return
    url, digest, size = asset_info(release)
    tag = release["tag_name"]
    print("可更新：" + current + " → " + tag)
    print("来源：https://github.com/" + REPO + "/releases")
    if not args.install:
        print("双击 Update.command 确认升级。")
        return
    print("请先退出所有 DevDisk Manager 实例。仅替换二进制，数据和配置保持原位。")
    if input("输入 UPDATE 确认，其他输入取消：").strip() != "UPDATE":
        print("已取消。")
        return
    payload = request(url, LIMIT)
    if len(payload) != size:
        raise ValueError("release size mismatch")
    backup = install(binary, payload, digest, tag)
    print("更新成功。旧版保留：" + str(backup))
    print("若需回退，请退出程序，用该旧版文件替换同目录 devdisk-manager。")


if __name__ == "__main__":
    try:
        main()
    except (Exception, KeyboardInterrupt) as error:
        print("更新未完成：" + type(error).__name__ + "。请检查网络、Release、系统许可及程序占用；原数据不会被更新器修改。", file=sys.stderr)
        sys.exit(1)
