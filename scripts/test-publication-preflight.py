import importlib.util
from pathlib import Path
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("check", Path(__file__).with_name("publication-preflight.py"))
check = importlib.util.module_from_spec(spec)
spec.loader.exec_module(check)


class Preflight(unittest.TestCase):
    def setUp(self):
        self.service = dict(container_name=check.ROUTE["mango"], image="local:test",
                            volumes=[dict(type="bind", source=src, target=target, read_only=not rw)
                                     for target, (src, rw) in check.mango_mounts().items()])

    def test_baseline(self):
        check.candidate(self.service)

    def test_mount_drift(self):
        for index, change in [(0, {"source": "/new-db"}), (1, {"read_only": True}),
                              (1, {"source": "/staging"}), (1, {"type": "volume"}),
                              (1, {"bind": {"selinux": "Z"}}), (2, {"read_only": False})]:
            with self.subTest(change=change), patch.dict(self.service["volumes"][index], change):
                with self.assertRaises(ValueError):
                    check.candidate(self.service)

    def test_missing_mount(self):
        self.service["volumes"].pop(1)
        with self.assertRaises(ValueError):
            check.candidate(self.service)

    def test_overrides(self):
        for env in ({"MANGO_ISOLATED_PUBLICATION": "1"}, {"MANGO_DATA": "/tmp"}):
            self.service["environment"] = env
            with self.assertRaises(ValueError):
                check.candidate(self.service)

    def test_failed_permission_probe_stops_check(self):
        model = {"services": {"mango": self.service}}
        live = {"Config": {"Env": []}, "Mounts": []}
        with patch.object(check, "running", return_value=live), patch.object(
            check, "docker", side_effect=[check.json.dumps(model), "10001\n999", "10001\n999",
                                          ValueError("write access denied")]
        ):
            with self.assertRaisesRegex(ValueError, "write access denied"):
                check.check("test.yml")


if __name__ == "__main__":
    unittest.main()
