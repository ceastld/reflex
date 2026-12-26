import unittest

from release_request import release_request


def manifest(number):
    return f'[workspace.package]\nversion = "{number}"\n'


def package(name, number):
    return f'[[package]]\nname = "{name}"\nversion = "{number}"\n'


CORE = package("omnitrigger-core", "1.10.0")
WINDOWS = package("omnitrigger-windows", "1.10.0")
PROBE = package("omnitrigger-js-probe", "0.1.0")


class ReleaseRequestTests(unittest.TestCase):
    def plan(self, number, notes="", lock=CORE + WINDOWS + PROBE):
        files = {
            f"docs/releases/v{number}.md": notes,
            "tools/js-engine-probe/Cargo.lock": lock,
        }
        return release_request(manifest("1.9.9"), manifest(number), files.__getitem__)

    def test_only_product_version_increase_requests_release(self):
        previous = manifest("1.9.9")
        self.assertIsNone(release_request(previous, previous + '[dependencies]\na = "2.0.0"', None))
        self.assertEqual(self.plan("1.10.0", "# OmniTrigger v1.10.0\n\n- 更新"),
                         ("v1.10.0", "docs/releases/v1.10.0.md"))

    def test_probe_must_lock_both_local_packages_at_the_new_version(self):
        notes = "# Reflex v1.10.0\n\n- 更新"
        for name, other in (("omnitrigger-core", WINDOWS), ("omnitrigger-windows", CORE)):
            with self.subTest(name=name), self.assertRaisesRegex(ValueError, name):
                self.plan("1.10.0", notes, PROBE + other + package(name, "1.9.9"))

    def test_external_package_cannot_replace_or_hide_a_local_dependency(self):
        notes = "# Reflex v1.10.0\n\n- 更新"
        external = CORE + 'source = "registry+https://example.org"\n'
        for local in ("", package("omnitrigger-core", "1.9.9")):
            with self.subTest(local=local), self.assertRaisesRegex(ValueError, "omnitrigger-core"):
                self.plan("1.10.0", notes, PROBE + WINDOWS + local + external)
        self.assertIsNotNone(self.plan("1.10.0", notes, PROBE + WINDOWS + CORE + external))

    def test_rejects_downgrade_invalid_version_and_wrong_or_empty_notes(self):
        for number in ("1.9.8", "1.9.10-rc1", "01.9.10", "1.9.10\nextra"):
            with self.subTest(number=number), self.assertRaises(ValueError):
                self.plan(number, f"## {number}\n- 更新")
        for notes in ("", "## 1.9.100\n- 更新", "## 1.9.10\n \n"):
            with self.subTest(notes=notes), self.assertRaises(ValueError):
                self.plan("1.9.10", notes)
