"""Privileged BlueZ DeviceID editor, invoked by LibrePods through pkexec."""
import base64
import os
import re
import stat
import subprocess
import sys
import tempfile

CONFIG = "/etc/bluetooth/main.conf"
APPLE_ID = "bluetooth:004C:0000:0000"
MARKER = "# LibrePods previous DeviceID: "
KEY = re.compile(r"^\s*DeviceID\s*=")
SECTION = re.compile(r"^\s*\[([^]]+)\]\s*(?:[#;].*)?$")


def update_config(content, enabled):
    """Change only General/DeviceID, keeping the original line for restoration."""
    lines = content.splitlines(keepends=True)
    general = None
    end = len(lines)
    for i, line in enumerate(lines):
        match = SECTION.match(line.rstrip("\r\n"))
        if match and match.group(1) == "General":
            if general is not None:
                raise ValueError("More than one [General] section in Bluetooth configuration")
            general = i
        elif match and general is not None and end == len(lines):
            end = i
    if general is None:
        raise ValueError("Bluetooth configuration has no [General] section")
    keys = [i for i in range(general + 1, end) if KEY.match(lines[i])]
    markers = [i for i in range(general + 1, end) if lines[i].startswith(MARKER)]
    if len(keys) > 1 or len(markers) > 1:
        raise ValueError("Multiple DeviceID settings or LibrePods markers; resolve them first")
    apple = bool(keys and lines[keys[0]].split("=", 1)[1].strip().lower() == APPLE_ID.lower())
    if markers and (not apple or keys[0] != markers[0] + 1):
        raise ValueError("The managed DeviceID was changed outside LibrePods; resolve it first")
    if enabled:
        if apple:
            return content
        original = lines[keys[0]] if keys else ""
        encoded = base64.b64encode(original.encode("utf-8")).decode("ascii") if original else (
            "none" if lines[general].endswith(("\n", "\r")) else "none-no-final-newline"
        )
        block = [MARKER + encoded + "\n", "DeviceID = " + APPLE_ID + "\n"]
        if keys:
            lines[keys[0]:keys[0] + 1] = block
        else:
            if not lines[general].endswith(("\n", "\r")):
                lines[general] += "\n"
            lines[general + 1:general + 1] = block
    elif markers:
        value = lines[markers[0]][len(MARKER):].strip()
        try:
            previous = "" if value in ("none", "none-no-final-newline") else base64.b64decode(value, validate=True).decode("utf-8")
        except (ValueError, UnicodeError) as exc:
            raise ValueError("The saved DeviceID is invalid; refusing to overwrite it") from exc
        if previous and not KEY.match(previous):
            raise ValueError("The saved DeviceID is invalid; refusing to overwrite it")
        lines[markers[0]:keys[0] + 1] = [previous] if previous else []
        if value == "none-no-final-newline" and len(lines) == general + 1:
            lines[general] = lines[general].removesuffix("\n")
    elif apple:
        # An externally configured Apple ID has no saved value to restore.
        lines[keys[0]] = "# " + lines[keys[0]]
    return "".join(lines)


def read_config(path):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
    with os.fdopen(fd, "rb") as file:
        metadata = os.fstat(file.fileno())
        if not stat.S_ISREG(metadata.st_mode):
            raise ValueError("Bluetooth configuration is not a regular file")
        return file.read(), metadata


def write_config(path, data, metadata):
    directory = os.path.dirname(path)
    fd, temp = tempfile.mkstemp(prefix=".librepods-deviceid-", dir=directory)
    try:
        with os.fdopen(fd, "wb") as file:
            os.fchown(file.fileno(), metadata.st_uid, metadata.st_gid)
            os.fchmod(file.fileno(), stat.S_IMODE(metadata.st_mode))
            file.write(data)
            file.flush()
            os.fsync(file.fileno())
        os.replace(temp, path)
    finally:
        if os.path.exists(temp):
            os.unlink(temp)


def apply(enabled):
    original, metadata = read_config(CONFIG)
    updated = update_config(original.decode("utf-8"), enabled).encode("utf-8")
    if updated == original:
        return
    write_config(CONFIG, updated, metadata)
    try:
        subprocess.run(["/usr/bin/systemctl", "restart", "bluetooth.service"], check=True,
                       stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    except (OSError, subprocess.CalledProcessError) as exc:
        write_config(CONFIG, original, metadata)
        subprocess.run(["/usr/bin/systemctl", "restart", "bluetooth.service"], check=False,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        raise RuntimeError("Bluetooth could not restart; the previous configuration was restored") from exc


if __name__ == "__main__":
    try:
        if len(sys.argv) != 2 or sys.argv[1] not in ("enable", "disable"):
            raise ValueError("Expected enable or disable")
        apply(sys.argv[1] == "enable")
    except (OSError, UnicodeError, ValueError, RuntimeError) as exc:
        print(str(exc), file=sys.stderr)
        sys.exit(1)
