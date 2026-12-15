"""Regression checks for the release workflow, without network or credentials."""

from pathlib import Path
import tempfile
import unittest

import release_flow as flow

A, B = "a" * 40, "b" * 40
MAIN = "refs/heads/main"
TAG = "v0.3.3"


class Fixture:
    def __init__(self, *, tag_sha=None, draft=True):
        self.tag = tag_sha
        self.release = {"id": 10, "draft": draft, "tag_name": TAG, "target_commitish": A}
        self.main_ancestors = {A}
        self.remote = {}
        self.writes = []
        self.corrupt_upload = False

    def releases(self, tag):
        return self.release if tag == TAG else None

    def tag_sha(self, tag):
        return self.tag if tag == TAG else None

    def ensure_main_ancestor(self, sha):
        flow.require(sha in self.main_ancestors, "Not on main")

    def assets(self, release_id):
        return list(self.remote.values())

    def upload(self, tag, file, *, replace):
        self.writes.append("upload")
        self.remote[file.name] = {
            "name": file.name, "state": "uploaded",
            "digest": "corrupt" if self.corrupt_upload else flow.digest(file),
        }

    def publish(self, release_id):
        self.writes.append("publish")
        assert len(self.remote) == self.expected
        self.release["draft"] = False
        self.tag = self.release["target_commitish"]
        return self.release


class ResolveTest(unittest.TestCase):
    def test_release_please_draft_before_git_tag_exists(self):
        self.assertEqual(flow.resolve(Fixture(), "push", MAIN, A, rp_created=True,
                                      rp_tag=TAG, rp_sha=A), (TAG, A, 10, True))

    def test_regular_main_push_does_not_publish(self):
        self.assertIsNone(flow.resolve(Fixture(), "push", MAIN, A))

    def test_main_run_sha_must_match_release_please(self):
        with self.assertRaisesRegex(ValueError, "different source"):
            flow.resolve(Fixture(), "push", MAIN, B, rp_created=True, rp_tag=TAG, rp_sha=A)

    def test_release_please_target_must_match_returned_draft(self):
        gh = Fixture()
        gh.release["target_commitish"] = B
        with self.assertRaisesRegex(ValueError, "did not create a draft"):
            flow.resolve(gh, "push", MAIN, A, rp_created=True, rp_tag=TAG, rp_sha=A)

    def test_manual_repairs_existing_draft_from_later_main(self):
        self.assertEqual(flow.resolve(Fixture(), "workflow_dispatch", MAIN, B, TAG),
                         (TAG, A, 10, False))

    def test_manual_does_not_allow_non_main(self):
        with self.assertRaisesRegex(ValueError, "from main"):
            flow.resolve(Fixture(), "workflow_dispatch", "refs/heads/feature", A, TAG)

    def test_manual_does_not_allow_draft_outside_main(self):
        gh = Fixture()
        gh.main_ancestors.clear()
        with self.assertRaisesRegex(ValueError, "Not on main"):
            flow.resolve(gh, "workflow_dispatch", MAIN, B, TAG)

    def test_manual_does_not_allow_moved_tag(self):
        with self.assertRaisesRegex(ValueError, "does not match"):
            flow.resolve(Fixture(tag_sha=B), "workflow_dispatch", MAIN, B, TAG)

    def test_manual_does_not_interpret_branch_as_draft_commit(self):
        gh = Fixture()
        gh.release["target_commitish"] = "main"
        with self.assertRaisesRegex(ValueError, "full release commit"):
            flow.resolve(gh, "workflow_dispatch", MAIN, B, TAG)

    def test_manual_rejects_absent_tag_and_draft(self):
        gh = Fixture()
        gh.release = None
        with self.assertRaisesRegex(ValueError, "No existing tag or"):
            flow.resolve(gh, "workflow_dispatch", MAIN, B, TAG)

    def test_manual_rejects_non_tag_input(self):
        with self.assertRaisesRegex(ValueError, "version tag"):
            flow.resolve(Fixture(), "workflow_dispatch", MAIN, B, "main")

    def test_existing_tag_resolves_commit(self):
        gh = Fixture(tag_sha=A)
        gh.release = None
        self.assertEqual(flow.resolve(gh, "workflow_dispatch", MAIN, B, TAG), (TAG, A, "", False))
        self.assertEqual(flow.resolve(gh, "push", f"refs/tags/{TAG}", A), (TAG, A, "", False))
        with self.assertRaisesRegex(ValueError, "changed"):
            flow.resolve(gh, "push", f"refs/tags/{TAG}", B)

    def test_existing_public_release_is_not_republished(self):
        gh = Fixture(tag_sha=A, draft=False)
        names = flow.required_assets(TAG)
        expected = names | {f"{name}.sha256" for name in names} | {"SHA256SUMS.txt"}
        for name in expected:
            gh.remote[name] = {"name": name, "state": "uploaded", "digest": "sha256:ok"}
        self.assertIsNone(flow.resolve(gh, "push", f"refs/tags/{TAG}", A))
        self.assertIsNone(flow.resolve(gh, "workflow_dispatch", MAIN, B, TAG))
        self.assertEqual(gh.writes, [])

    def test_release_please_published_release_uploads_missing_assets(self):
        gh = Fixture(tag_sha=A, draft=False)
        self.assertEqual(flow.resolve(gh, "push", MAIN, A, rp_created=True,
                                      rp_tag=TAG, rp_sha=A), (TAG, A, 10, True))
        self.assertEqual(flow.resolve(gh, "workflow_dispatch", MAIN, B, TAG),
                         (TAG, A, 10, False))


class DraftTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.path = Path(tmp.name)
        self.names = flow.required_assets(TAG)
        self.gh = Fixture()
        self.names |= {name + ".sha256" for name in self.names} | {"SHA256SUMS.txt"}
        self.gh.expected = len(self.names)
        for name in self.names:
            (self.path / name).write_text(name, encoding="utf-8")

    def test_draft_publishes_only_after_uploaded_digest_readback(self):
        flow.publish_draft(self.gh, TAG, A, "10", self.path)
        self.assertEqual(self.gh.writes, ["upload"] * self.gh.expected + ["publish"])

    def test_missing_windows_payload_does_not_mutate_draft(self):
        (self.path / "agent-buddy-daemon-windows-x86_64.exe").unlink()
        with self.assertRaisesRegex(ValueError, "Missing artifacts"):
            flow.publish_draft(self.gh, TAG, A, "10", self.path)
        self.assertEqual(self.gh.writes, [])

    def test_readback_mismatch_keeps_draft(self):
        self.gh.corrupt_upload = True
        with self.assertRaisesRegex(ValueError, "digests do not match"):
            flow.publish_draft(self.gh, TAG, A, "10", self.path)
        self.assertNotIn("publish", self.gh.writes)
        self.assertTrue(self.gh.release["draft"])

    def test_partial_draft_resumes_without_reuploading_matching_asset(self):
        path = self.path / "SHA256SUMS.txt"
        self.gh.remote[path.name] = {
            "name": path.name, "state": "uploaded", "digest": flow.digest(path),
        }
        flow.publish_draft(self.gh, TAG, A, "10", self.path)
        self.assertEqual(self.gh.writes, ["upload"] * (self.gh.expected - 1) + ["publish"])

    def test_mismatched_tag_prevents_uploads(self):
        self.gh.tag = B
        with self.assertRaisesRegex(ValueError, "does not match"):
            flow.publish_draft(self.gh, TAG, A, "10", self.path)
        self.assertEqual(self.gh.writes, [])

    def test_published_release_uploads_assets_without_republishing(self):
        self.gh.release["draft"] = False
        self.gh.tag = A
        flow.publish_draft(self.gh, TAG, A, "10", self.path)
        self.assertEqual(self.gh.writes, ["upload"] * self.gh.expected)

    def test_selected_draft_id_must_not_change(self):
        self.gh.release["id"] = 11
        with self.assertRaisesRegex(ValueError, "no longer the selected release"):
            flow.publish_draft(self.gh, TAG, A, "10", self.path)
        self.assertEqual(self.gh.writes, [])


if __name__ == "__main__":
    unittest.main()
