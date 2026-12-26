import copy
import importlib.util
import io
import json
from pathlib import Path
import unittest
from unittest.mock import patch
from urllib.error import HTTPError

spec = importlib.util.spec_from_file_location("notification", Path(__file__).with_name("notify-update-api.py"))
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


def release():
    tag = "v0.2.0"
    return {"tag_name": tag, "draft": False, "prerelease": True, "published_at": "2026-11-02T00:00:00Z",
            "html_url": f"{module.BASE}/tag/{tag}", "assets": [
                {"name": name, "size": 100, "state": "uploaded", "digest": "sha256:" + "a" * 64,
                 "browser_download_url": f"{module.BASE}/download/{tag}/{name}"}
                for name in ("OmniTrigger-0.2.0-windows-x86_64.zip", "SHA256SUMS.txt")]}


class NotificationTests(unittest.TestCase):
    def run_cli(self, *args):
        with patch.object(module.sys, "argv", ["notify-update-api.py", *args]), patch.object(module.sys, "stdout"):
            module.main()

    @patch.dict(module.os.environ, {"RELEASE_TAG": "v0.2.0", "RELEASE_READ_TOKEN": "read-only",
                                    "APP_UPDATES_DISPATCH_TOKEN": "dispatch-only"}, clear=True)
    def test_release_lookup_and_dispatch_use_separate_credentials(self):
        accepted = io.BytesIO()
        accepted.status = 204
        with patch.object(module, "urlopen", side_effect=[io.BytesIO(json.dumps(release()).encode()), accepted]) as send:
            self.run_cli()
        lookup, dispatch = [call.args[0] for call in send.call_args_list]
        self.assertEqual(lookup.get_method(), "GET")
        self.assertEqual(lookup.full_url, "https://api.github.com/repos/ceastld/reflex/releases/tags/v0.2.0")
        self.assertEqual(lookup.get_header("Authorization"), "Bearer read-only")
        self.assertEqual(dispatch.get_method(), "POST")
        self.assertEqual(dispatch.full_url, "https://api.github.com/repos/ceastld/app-updates/dispatches")
        self.assertEqual(dispatch.get_header("Authorization"), "Bearer dispatch-only")
        self.assertEqual(json.loads(dispatch.data), module.notification(release(), "v0.2.0"))
        for request in (lookup, dispatch):
            self.assertNotIn("Authorization", request.headers)  # 重定向时不转发令牌。

    @patch.dict(module.os.environ, {"APP_UPDATES_DISPATCH_TOKEN": "dispatch-only"}, clear=True)
    def test_local_dry_run_never_uses_dispatch_token(self):
        with patch.object(module, "urlopen", return_value=io.BytesIO(json.dumps(release()).encode())) as send:
            self.run_cli("--tag", "v0.2.0", "--dry-run")
        send.assert_called_once()
        self.assertIsNone(send.call_args.args[0].get_header("Authorization"))

    @patch.dict(module.os.environ, {"RELEASE_READ_TOKEN": "read-only", "APP_UPDATES_DISPATCH_TOKEN": "dispatch-only"}, clear=True)
    def test_failed_lookup_stops_before_dispatch(self):
        failure = HTTPError("https://api.github.com", 403, "rate limit exceeded", {}, None)
        with patch.object(module, "urlopen", side_effect=failure) as send, self.assertRaises(HTTPError):
            self.run_cli("--tag", "v0.2.0")
        send.assert_called_once()
        self.assertEqual(send.call_args.args[0].get_header("Authorization"), "Bearer read-only")

    def test_existing_public_preview_can_notify_expected_repository(self):
        result = module.notification(release(), "v0.2.0")
        self.assertEqual(result["client_payload"], {"product": "omnitrigger", "repository": "ceastld/reflex", "tag": "v0.2.0"})

    def test_drafts_incomplete_assets_and_other_repositories_cannot_notify(self):
        cases = []
        for key, value in [("draft", True), ("tag_name", "v0.3.0"), ("html_url", "https://example.test")]:
            bad = release()
            bad[key] = value
            cases.append(bad)
        for key, value in [("state", "new"), ("size", 0), ("digest", None), ("browser_download_url", "https://example.test/app.zip")]:
            bad = release()
            bad["assets"][0][key] = value
            cases.append(bad)
        bad = release()
        bad["assets"].pop()
        cases.append(bad)
        for item in cases:
            with self.subTest(item=item), self.assertRaises(ValueError):
                module.notification(copy.deepcopy(item), "v0.2.0")


if __name__ == "__main__":
    unittest.main()
