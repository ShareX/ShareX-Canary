import importlib.util
from pathlib import Path
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location(
    "storage", Path(__file__).with_name("check-release-storage.py")
)
storage = importlib.util.module_from_spec(spec)
spec.loader.exec_module(storage)


class StorageTests(unittest.TestCase):
    def test_private_non_archived_repos_and_target_across_pages(self):
        artifacts = [{"artifacts": [{"expired": False, "size_in_bytes": 10}]},
                     {"artifacts": [{"expired": True, "size_in_bytes": 1000},
                                    {"expired": False, "size_in_bytes": 5}]}]
        responses = {
            "orgs/org/repos?type=private&per_page=100": [
                [{"full_name": "org/active", "private": True, "archived": False},
                 {"full_name": "org/old", "private": True, "archived": True}],
                [{"full_name": "ORG/TARGET", "private": True, "archived": False},
                 {"full_name": "org/public", "private": False, "archived": False}],
            ],
            "repos/org/active/actions/artifacts?per_page=100": artifacts,
            "repos/org/target/actions/artifacts?per_page=100": artifacts,
        }
        with patch.object(storage, "api", side_effect=lambda url, **_: responses[url]) as api:
            self.assertEqual(storage.active_sizes("org/target"), {"org/active": 15, "org/target": 15})
            self.assertEqual(api.call_count, 3)

    def test_personal_fallback_and_org_error(self):
        for owner_type in ("User", "Organization"):
            with self.subTest(owner_type=owner_type), patch.object(
                storage, "api", side_effect=[
                    RuntimeError("cannot enumerate"), {"type": owner_type}, [{"artifacts": []}],
                ]
            ), patch("builtins.print"):
                if owner_type == "User":
                    self.assertEqual(storage.active_sizes("owner/repo"), {"owner/repo": 0})
                else:
                    with self.assertRaisesRegex(RuntimeError, "cannot enumerate"):
                        storage.active_sizes("owner/repo")

    def test_thresholds_include_boundary(self):
        for size, code, message in ((349, 0, ""), (350, 0, "Warning:"), (450, 1, "Error:")):
            with self.subTest(size=size), patch.object(
                storage, "active_sizes", return_value={"org/repo": size * storage.MIB}
            ), patch("builtins.print") as output:
                self.assertEqual(storage.check("org/repo", 350, 450), code)
                self.assertEqual(output.call_count, 3 if message else 2)
                self.assertIn("org/repo", str(output.call_args_list[1]))
                if message:
                    self.assertTrue(output.call_args.args[0].startswith(message))
