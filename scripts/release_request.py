"""只为本次推送中明确递增的三段版本生成发布请求。"""

import os
from pathlib import Path
import re
import subprocess
import tomllib


MANIFEST = "Cargo.toml"
PROBE_LOCK = "tools/js-engine-probe/Cargo.lock"


def version(manifest):
    value = tomllib.loads(manifest)["workspace"]["package"]["version"]
    if not re.fullmatch(r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}", value):
        raise ValueError(f"自动发布只接受三段数字版本，实际为 {value}")
    return tuple(map(int, value.split(".")))


def check_probe_lock(content, number):
    # 仅升级版本时 CI 可能跳过脚本专项，根工作区的 --locked 不检查这个独立工具。
    packages = tomllib.loads(content).get("package", [])
    for name in ("omnitrigger-core", "omnitrigger-windows"):
        versions = [p["version"] for p in packages if p["name"] == name and "source" not in p]
        if versions != [number]:
            actual = "、".join(versions) or "缺失"
            raise ValueError(f"{PROBE_LOCK} 中的本地包 {name} 应为 {number}，实际为 {actual}")


def release_request(previous, current, read_file):
    if previous == current:
        return None
    before, after = version(previous), version(current)
    if after == before:
        return None
    if after < before:
        raise ValueError("版本号回退，拒绝自动发布")
    number = ".".join(map(str, after))
    tag = f"v{number}"
    path = f"docs/releases/{tag}.md"
    title, _, body = read_file(path).strip().partition("\n")
    if (not title.startswith("#") or not body.strip()
            or not re.search(rf"(?<![0-9.]){re.escape(number)}(?![0-9.])", title)):
        raise ValueError(f"{path} 需要包含 {number} 的标题和非空正文")
    check_probe_lock(read_file(PROBE_LOCK), number)
    return tag, path


if __name__ == "__main__":
    base = os.environ["PUSH_BEFORE"]
    if not re.fullmatch("[a-f0-9]{40}", base) or base == "0" * 40:
        raise SystemExit("无法确定推送前的版本，停止自动发布")
    # 使用整个推送的基线，兼容一次推送多次提交及合并提交。
    old = subprocess.check_output([
        "gh", "api", "-H", "Accept: application/vnd.github.raw+json",
        f"repos/{os.environ['GITHUB_REPOSITORY']}/contents/{MANIFEST}?ref={base}",
    ], timeout=30).decode("utf-8")
    request = release_request(old, Path(MANIFEST).read_text(encoding="utf-8"),
                              lambda path: Path(path).read_text(encoding="utf-8-sig"))
    if request:
        tag, path = request
        with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
            print(f"tag={tag}\nnotes={path}", file=output)
        print(f"{tag} 等待所有检查通过后发布")
    else:
        print("产品版本未变，跳过发布")
