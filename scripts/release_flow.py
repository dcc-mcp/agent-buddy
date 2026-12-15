"""Resolve immutable Agent Buddy release sources and publish verified draft assets."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess

TAG_RE = re.compile(r"v[0-9]+\.[0-9]+\.[0-9]+(?:-[0-9A-Za-z]+(?:[.-][0-9A-Za-z]+)*)?")
SHA_RE = re.compile(r"[0-9a-f]{40}")
TARGETS = {
    "x86_64-pc-windows-msvc": ("windows-x86_64.exe", "zip"),
    "x86_64-unknown-linux-gnu": ("linux-x86_64", "tar.gz"),
    "aarch64-apple-darwin": ("darwin-aarch64", "tar.gz"),
    "x86_64-apple-darwin": ("darwin-x86_64", "tar.gz"),
}


def require(condition, message):
    if not condition:
        raise ValueError(message)


def valid_tag(tag):
    require(TAG_RE.fullmatch(tag), "Expected a version tag, e.g. v0.3.3")
    return tag


def valid_sha(sha):
    require(isinstance(sha, str) and SHA_RE.fullmatch(sha), "Expected a full release commit SHA")
    return sha


def digest(path):
    with path.open("rb") as stream:
        return "sha256:" + hashlib.file_digest(stream, "sha256").hexdigest()


class GitHub:
    def __init__(self, repo):
        self.repo = repo

    def api(self, suffix, *, pages=False, fields=()):
        args = ["gh", "api", f"repos/{self.repo}/{suffix}"]
        if pages:
            args += ["--paginate", "--slurp"]
        if fields:
            args += ["-X", "PATCH", *fields]
        return json.loads(subprocess.check_output(args, text=True, encoding="utf-8"))

    def releases(self, tag):
        releases = [r for page in self.api("releases?per_page=100", pages=True)
                    for r in page if r["tag_name"] == tag]
        require(len(releases) <= 1, f"Multiple releases found for {tag}")
        return releases[0] if releases else None

    def tag_sha(self, tag):
        ref = f"refs/tags/{tag}"
        refs = self.api(f"git/matching-refs/tags/{tag}")
        if not any(r["ref"] == ref for r in refs):
            return None
        return valid_sha(self.api(f"commits/{ref}")["sha"])

    def ensure_main_ancestor(self, sha):
        comparison = self.api(f"compare/{sha}...main")
        require(comparison["status"] in ("identical", "ahead"),
                "Draft release commit is not reachable from main")

    def assets(self, release_id):
        return [asset for page in self.api(f"releases/{release_id}/assets?per_page=100", pages=True)
                for asset in page]

    def upload(self, tag, file, *, replace):
        cmd = ["gh", "release", "upload", tag, str(file), "--repo", self.repo]
        if replace:
            cmd.append("--clobber")
        subprocess.run(cmd, check=True)

    def publish(self, release_id):
        return self.api(f"releases/{release_id}", fields=("-F", "draft=false"))


def release_source(release, tag_sha):
    target = release.get("target_commitish", "")
    if SHA_RE.fullmatch(target or ""):
        sha = valid_sha(target)
        require(tag_sha in (None, sha), "Existing tag does not match the release commit")
        return sha
    require(not release.get("draft"), "Expected a full release commit SHA")
    require(tag_sha is not None, f"Published release {release['tag_name']} has no tag")
    return valid_sha(tag_sha)


def release_assets_complete(github, release_id, tag):
    names = required_assets(tag)
    expected = names | {f"{name}.sha256" for name in names} | {"SHA256SUMS.txt"}
    remote = {asset["name"] for asset in github.assets(release_id) if asset.get("state") == "uploaded"}
    return expected <= remote


def resolve(github, event, ref, event_sha, input_tag="", rp_created=False, rp_tag="", rp_sha=""):
    """Only merge-generated releases, preexisting tags, or explicit main repairs may release."""
    if event == "workflow_dispatch":
        require(ref == "refs/heads/main", "Run a release repair from main")
        tag = valid_tag(input_tag)
    elif event == "push" and ref.startswith("refs/tags/v"):
        tag = valid_tag(ref.removeprefix("refs/tags/"))
    elif event == "push" and ref == "refs/heads/main" and rp_created:
        tag = valid_tag(rp_tag)
        sha = valid_sha(rp_sha)
        require(sha == valid_sha(event_sha), "Release Please selected a different source than this run")
    else:
        return None

    release = github.releases(tag)
    tag_sha = github.tag_sha(tag)
    if release and not release["draft"]:
        require(tag_sha is not None, f"Published release {tag} has no tag")
        if event == "push" and ref.startswith("refs/tags/"):
            require(tag_sha == valid_sha(event_sha), "Release tag changed after the triggering push")
        if release_assets_complete(github, release["id"], tag):
            return None  # All verified assets are already uploaded; never republish a completed release.
        if event == "push" and ref.startswith("refs/tags/"):
            # Tag push created by release-please will be handled by the main release run unless assets are missing.
            sha = valid_sha(tag_sha)
            return tag, sha, release["id"], False
        if event == "push" and ref == "refs/heads/main":
            require(release_source(release, tag_sha) == sha,
                    "Release Please did not create a release at its reported commit")
            return tag, sha, release["id"], True
        # workflow_dispatch repair on an incomplete published release
        sha = release_source(release, tag_sha)
        github.ensure_main_ancestor(sha)
        return tag, sha, release["id"], False

    if event == "push" and ref == "refs/heads/main":
        require(release is not None and release_source(release, tag_sha) == sha,
                "Release Please did not create a draft at its reported commit")
    elif event == "push":
        require(tag_sha is not None and tag_sha == valid_sha(event_sha),
                "Release tag changed after the triggering push")
        sha = tag_sha
        if release:
            release_source(release, tag_sha)
    elif release:
        sha = release_source(release, tag_sha)
        github.ensure_main_ancestor(sha)
    else:
        require(tag_sha is not None, "No existing tag or Release Please draft for this version")
        sha = tag_sha
    return tag, sha, release["id"] if release else "", event == "push" and ref == "refs/heads/main"


def required_assets(tag):
    version = valid_tag(tag)[1:]
    names = {
        f"agent-buddy-{version}.tgz",
        f"agent_buddy-{version}-py3-none-any.whl",
        f"agent_buddy-{version}.tar.gz",
        "agent-buddy-daemon-macos-universal2",
        "agent-buddy-macos-universal2",
    }
    for target, (suffix, archive_ext) in TARGETS.items():
        names.update({
            # Canonical distribution consumed by Core's component installer.
            f"dcc-buddy-{version}-{target}.{archive_ext}",
            f"dcc-buddy-install-manifest-{target}.json",
            # Legacy distribution retained for self-update clients that
            # resolve the agent-buddy archive name verbatim.
            f"agent-buddy-{version}-{target}.{archive_ext}",
            f"agent-buddy-install-manifest-{target}.json",
            f"agent-buddy-daemon-{suffix}",
            f"agent-buddy-{suffix}",
        })
    return names


def verify_local_assets(path, tag):
    names = required_assets(tag)
    expected = names | {f"{name}.sha256" for name in names} | {"SHA256SUMS.txt"}
    files = {p.name for p in path.iterdir() if p.is_file() and not p.is_symlink()}
    require(not (expected - files), f"Missing artifacts: {sorted(expected - files)}")
    require(not (files - expected - {f"{name}.minisig" for name in names | {"SHA256SUMS.txt"}}),
            "Unexpected artifact names")
    return {name: digest(path / name) for name in sorted(files)}


def publish_draft(github, tag, sha, release_id, path):
    require(release_id.isdecimal(), "Invalid release id")

    def verify_release():
        release = github.releases(tag)
        require(release and str(release["id"]) == release_id,
                "Release is no longer the selected release")
        require(release_source(release, github.tag_sha(tag)) == sha, "Release target changed")
        return release

    verify_release()
    expected = verify_local_assets(path, tag)
    remote = {asset["name"]: asset for asset in github.assets(release_id)}
    require(not (remote.keys() - expected.keys()), "Unexpected remote assets on release")
    for name, file_digest in expected.items():
        asset = remote.get(name)
        if not asset or asset["state"] != "uploaded" or asset.get("digest") != file_digest:
            github.upload(tag, path / name, replace=asset is not None)
    uploaded = github.assets(release_id)
    require(len(uploaded) == len(expected)
            and all(a["state"] == "uploaded" for a in uploaded)
            and {a["name"]: a.get("digest") for a in uploaded} == expected,
            "GitHub release asset digests do not match the verified files")
    current = verify_release()
    if current["draft"]:
        released = github.publish(release_id)
        require(released["tag_name"] == tag and not released["draft"] and github.tag_sha(tag) == sha,
                "Published tag did not resolve to the verified commit")
    else:
        require(github.tag_sha(tag) == sha,
                "Published tag did not resolve to the verified commit")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["resolve", "publish-draft", "verify-assets", "verify-tag"])
    args = parser.parse_args()
    env = os.environ
    if args.mode == "verify-assets":
        verify_local_assets(Path("artifacts"), env["TAG"])
        return
    github = GitHub(env["GITHUB_REPOSITORY"])
    if args.mode == "verify-tag":
        tag = valid_tag(env["TAG"])
        require(github.releases(tag) is None, "A release already exists for the standalone tag")
        require(github.tag_sha(tag) == valid_sha(env["RELEASE_SHA"]), "Standalone release tag changed")
        return
    if args.mode == "publish-draft":
        publish_draft(github, valid_tag(env["TAG"]), valid_sha(env["RELEASE_SHA"]),
                      env["RELEASE_ID"], Path("artifacts"))
        return
    result = resolve(github, env["GITHUB_EVENT_NAME"], env["GITHUB_REF"], env["GITHUB_SHA"],
                     env.get("INPUT_TAG", ""), env.get("RP_CREATED") == "true",
                     env.get("RP_TAG", ""), env.get("RP_SHA", ""))
    with open(env["GITHUB_OUTPUT"], "a", encoding="utf-8") as output:
        if result:
            tag, sha, release_id, automatic = result
            print(f"should_release=true\ntag={tag}\nsha={sha}\nrelease_id={release_id}"
                  f"\nfrom_release_please={str(automatic).lower()}", file=output)
        else:
            print("should_release=false", file=output)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, subprocess.CalledProcessError) as error:
        raise SystemExit(str(error))
