"""Package release archives and verified install manifests for DCC Buddy.

The Core component installer (``dcc-mcp-cli components ensure dcc-buddy``)
consumes the canonical ``dcc-buddy-*`` archives, manifests and executables.
The historical ``agent-buddy-*`` assets are still published so existing
self-update clients, which download archives by exact name, keep working.
"""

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


def write_archive(stage: Path, path: Path, extension: str) -> None:
    if extension == "zip":
        with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as zf:
            for item in sorted(stage.rglob("*")):
                if item.is_file():
                    zf.write(item, item.relative_to(stage).as_posix())
    else:
        with tarfile.open(path, "w:gz") as tf:
            for item in sorted(stage.rglob("*")):
                tf.add(item, arcname=item.relative_to(stage).as_posix(), recursive=False)


def write_manifest(
    path: Path,
    *,
    name: str,
    version: str,
    target: str,
    archive_name: str,
    releases_base: str,
    tag: str,
    install_dirs: list[str],
    install_files: list[dict[str, str]],
    archive_digest: str,
) -> None:
    manifest = {
        "schema_version": 1,
        "name": name,
        "version": version,
        "target": target,
        "asset": {
            "name": archive_name,
            "url": f"{releases_base}/download/{tag}/{archive_name}",
            "sha256": archive_digest,
        },
        "install": {
            "directories": install_dirs,
            "files": install_files,
        },
    }
    path.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")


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
    # Core's `components ensure dcc-buddy` extracts the canonical daemon name
    # before probing its `manifest`; ship both names so self-update, which
    # downloads the archive by exact name, still finds the historical binaries.
    shutil.copy2(bin_dir / daemon_bin, stage / f"dcc-buddy-daemon{ext}")
    shutil.copy2(bin_dir / cli_bin, stage / f"dcc-buddy{ext}")
    shutil.copy2(bin_dir / daemon_bin, dist / os.environ["DAEMON_ASSET"])
    shutil.copy2(bin_dir / cli_bin, dist / os.environ["CLI_ASSET"])
    for doc in ("LICENSE", "README.md"):
        shutil.copy2(doc, stage / doc)
    shutil.copytree("assets", stage / "assets", dirs_exist_ok=True)
    shutil.copytree("skills", stage / "skills", dirs_exist_ok=True)

    if "windows" in target.split("-"):
        stage_motion(MOTION, stage / "dcc-buddy-motion")

    install_dirs = sorted(
        item.relative_to(stage).as_posix() for item in stage.rglob("*") if item.is_dir()
    )
    install_files = [
        {"path": item.relative_to(stage).as_posix(), "sha256": sha256(item)}
        for item in sorted(stage.rglob("*"))
        if item.is_file()
    ]
    repo = os.environ["REPO"]

    # Core pins the component's release origin to this exact URL and compares
    # it as a string, so the canonical manifest must use the dcc-buddy spelling
    # even though the workflow's REPO is the former agent-buddy name (GitHub
    # redirects it to the same downloads).
    canonical_releases = "https://github.com/dcc-mcp/dcc-buddy/releases"
    legacy_releases = f"https://github.com/{repo}/releases"

    # Canonical distribution consumed by Core. The archive carries both the
    # `dcc-buddy*` executables Core installs and the `agent-buddy*` pair used
    # by self-update, so one archive serves both contracts.
    canonical = f"dcc-buddy-{version}-{target}.{archive_ext}"
    canonical_path = dist / canonical
    write_archive(stage, canonical_path, archive_ext)
    write_manifest(
        dist / f"dcc-buddy-install-manifest-{target}.json",
        name="dcc-buddy",
        version=version,
        target=target,
        archive_name=canonical,
        releases_base=canonical_releases,
        tag=tag,
        install_dirs=install_dirs,
        install_files=install_files,
        archive_digest=sha256(canonical_path),
    )

    # Legacy distribution retained for installed clients that resolve the
    # `agent-buddy-*` archive name verbatim during self-update.
    legacy = f"agent-buddy-{version}-{target}.{archive_ext}"
    legacy_path = dist / legacy
    write_archive(stage, legacy_path, archive_ext)
    write_manifest(
        dist / f"agent-buddy-install-manifest-{target}.json",
        name="agent-buddy",
        version=version,
        target=target,
        archive_name=legacy,
        releases_base=legacy_releases,
        tag=tag,
        install_dirs=install_dirs,
        install_files=install_files,
        archive_digest=sha256(legacy_path),
    )
    shutil.rmtree(stage)


if __name__ == "__main__":
    main()
