"""Package release archive and verified install manifest for agent-buddy."""

from __future__ import annotations

import hashlib
import json
import os
import shutil
import tarfile
import zipfile
from pathlib import Path

from check_release import ROOT, check


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


MOTION = ROOT / "crates/agent-buddy-daemon/studio/portraits/motion"
CLIPS = {"idle", "thinking", "searching", "executing", "waiting", "speaking",
         "success", "failed", "mcp", "cua"}


def stage_motion(source: Path, destination: Path) -> None:
    """Ship one shared Windows pack. Only reviewed files enter the archive."""
    manifest = source / "manifest.json"
    manifest_bytes = manifest.read_bytes().replace(b"\r\n", b"\n")
    spec = json.loads(manifest_bytes)
    lock = json.loads((ROOT / "artwork.lock.json").read_bytes())
    prefix = "studio/portraits/motion/"
    if hashlib.sha256(manifest_bytes).hexdigest() != lock["sha256"][prefix + "manifest.json"]:
        raise ValueError("Artwork lock mismatch for motion manifest")
    studio = json.loads((ROOT / "brand/studio-manifest.json").read_bytes())
    required = {
        "product": "DCC Buddy", "parent": studio["version"], "format": "webp",
        "columns": 12, "rows": 10, "cell": 128, "frames": 120, "fps": 60,
        "layout": "row-major", "durationMs": 2000, "oneShot": ["success", "failed"],
        "dispatch": ["mcp", "cua"],
    }
    if any(spec.get(k) != v for k, v in required.items()):
        raise ValueError("Unsupported DCC Buddy motion manifest")
    if set(spec["actors"]) != {"classic", "fold", "chick"}:
        raise ValueError("Incomplete motion profiles")
    for actor, poses in spec["actors"].items():
        if set(poses) != CLIPS:
            raise ValueError(f"Incomplete motion clips for {actor}")
        (destination / actor).mkdir(parents=True, exist_ok=True)
        for clip, entry in poses.items():
            name = f"{actor}/{clip}.webp"
            path = destination / name
            shutil.copy2(source / name, path)
            if (entry["sha256"] != lock["sha256"][prefix + name]
                    or entry["unique"] != 120 or path.stat().st_size != entry["bytes"]
                    or path.stat().st_size > 3 * 1024 * 1024 or sha256(path) != entry["sha256"]):
                raise ValueError(f"Invalid DCC Buddy motion sheet {name}")
    (destination / manifest.name).write_bytes(manifest_bytes)


def main() -> None:
    tag = os.environ.get("INPUT_TAG") or os.environ["GITHUB_REF_NAME"]
    version = check(tag)
    target = os.environ["TARGET"]
    ext = os.environ.get("BIN_EXT", "")
    archive_ext = os.environ["ARCHIVE_EXT"]
    bin_dir = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / target / "release"
    dist = Path("dist")
    stage = dist / "stage"
    if stage.exists():
        shutil.rmtree(stage)
    stage.mkdir(parents=True, exist_ok=True)

    daemon_bin = f"agent-buddy-daemon{ext}"
    cli_bin = f"agent-buddy{ext}"
    shutil.copy2(bin_dir / daemon_bin, stage / daemon_bin)
    shutil.copy2(bin_dir / cli_bin, stage / cli_bin)
    shutil.copy2(bin_dir / daemon_bin, dist / os.environ["DAEMON_ASSET"])
    shutil.copy2(bin_dir / cli_bin, dist / os.environ["CLI_ASSET"])
    for doc in ("LICENSE", "README.md"):
        shutil.copy2(doc, stage / doc)
    shutil.copytree("assets", stage / "assets", dirs_exist_ok=True)
    shutil.copytree("skills", stage / "skills", dirs_exist_ok=True)

    if "windows" in target.split("-"):
        stage_motion(MOTION, stage / "dcc-buddy-motion")

    archive_name = f"agent-buddy-{version}-{target}.{archive_ext}"
    archive_path = dist / archive_name
    if archive_ext == "zip":
        with zipfile.ZipFile(archive_path, "w", zipfile.ZIP_DEFLATED) as zf:
            for item in sorted(stage.rglob("*")):
                if item.is_file():
                    zf.write(item, item.relative_to(stage).as_posix())
    else:
        with tarfile.open(archive_path, "w:gz") as tf:
            for item in sorted(stage.rglob("*")):
                tf.add(item, arcname=item.relative_to(stage).as_posix(), recursive=False)

    install_dirs = sorted(
        item.relative_to(stage).as_posix() for item in stage.rglob("*") if item.is_dir()
    )
    install_files = [
        {"path": item.relative_to(stage).as_posix(), "sha256": sha256(item)}
        for item in sorted(stage.rglob("*"))
        if item.is_file()
    ]
    repo = os.environ["REPO"]
    url = f"https://github.com/{repo}/releases/download/{tag}/{archive_name}"
    manifest = {
        "schema_version": 1,
        "name": "agent-buddy",
        "version": version,
        "target": target,
        "asset": {
            "name": archive_name,
            "url": url,
            "sha256": sha256(archive_path),
        },
        "install": {
            "directories": install_dirs,
            "files": install_files,
        },
    }
    manifest_path = dist / f"agent-buddy-install-manifest-{target}.json"
    manifest_path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    shutil.rmtree(stage)


if __name__ == "__main__":
    main()
