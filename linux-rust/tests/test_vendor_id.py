import importlib.util
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("vendor_id", Path(__file__).parents[1] / "src/vendor_id.py")
vendor_id = importlib.util.module_from_spec(spec)
spec.loader.exec_module(vendor_id)


class VendorIdTests(unittest.TestCase):
    def test_round_trip_absent_and_existing_device_id(self):
        for original in (
            "[General]",
            "[General]\n#DeviceID = example\n[Other]\nDeviceID = keep\n",
            "[General]\nName = bluez\n  DeviceID = usb:1234:5678:abcd\n[Other]\nKey=x\n",
        ):
            with self.subTest(original=original):
                enabled = vendor_id.update_config(original, True)
                self.assertIn("DeviceID = bluetooth:004C:0000:0000\n", enabled)
                self.assertEqual(vendor_id.update_config(enabled, True), enabled)
                self.assertEqual(vendor_id.update_config(enabled, False), original)

    def test_unmanaged_apple_id_can_be_disabled(self):
        original = "[General]\nDeviceID = bluetooth:004c:0000:0000\n"
        self.assertEqual(vendor_id.update_config(original, True), original)
        self.assertEqual(vendor_id.update_config(original, False), "[General]\n# DeviceID = bluetooth:004c:0000:0000\n")

    def test_ambiguous_or_externally_modified_config_is_rejected(self):
        for text in ("[Other]\n", "[General]\nDeviceID=a\nDeviceID=b\n", "[General]\n[Other]\n[General]\n"):
            with self.subTest(text=text), self.assertRaises(ValueError):
                vendor_id.update_config(text, True)
        managed = vendor_id.update_config("[General]\nDeviceID=usb:1:2:3\n", True)
        with self.assertRaises(ValueError):
            vendor_id.update_config(managed.replace("004C", "1234"), False)

    def test_restart_failure_restores_original_and_permissions(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "main.conf"
            original = b"[General]\nDeviceID = usb:1:2:3\n[Policy]\nValue=true\n"
            path.write_bytes(original)
            path.chmod(0o640)
            failure = subprocess.CalledProcessError(1, ["systemctl"])
            with patch.object(vendor_id, "CONFIG", str(path)), patch.object(vendor_id.subprocess, "run", side_effect=[failure, None]) as restart:
                with self.assertRaises(RuntimeError):
                    vendor_id.apply(True)
                self.assertEqual(restart.call_count, 2)
            self.assertEqual(path.read_bytes(), original)
            self.assertEqual(os.stat(path).st_mode & 0o777, 0o640)

    def test_apply_restarts_once_and_restores_previous_value(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "main.conf"
            original = b"[General]\nDeviceID = usb:1:2:3\n"
            path.write_bytes(original)
            with patch.object(vendor_id, "CONFIG", str(path)), patch.object(vendor_id.subprocess, "run") as restart:
                vendor_id.apply(True)
                self.assertIn(b"bluetooth:004C:0000:0000", path.read_bytes())
                vendor_id.apply(True)
                self.assertEqual(restart.call_count, 1)
                vendor_id.apply(False)
                self.assertEqual(path.read_bytes(), original)
                self.assertEqual(restart.call_count, 2)

    def test_symlink_config_is_not_followed(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "config"
            path.symlink_to("/etc/passwd")
            with self.assertRaises(OSError):
                vendor_id.read_config(str(path))


if __name__ == "__main__":
    unittest.main()
