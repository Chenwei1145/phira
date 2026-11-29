"""Prepare redistributable resources and verify a real iOS device IPA."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import struct
import subprocess
import tempfile
import time
import unittest
import urllib.request
import zipfile

ROOT = Path(__file__).resolve().parents[1]
BUNDLE_ID = "io.github.chenwei1145.phira.multiplayer"
FONT_COMMIT = "5026800714d07231937d92eb4cceabf06e05d74e"
FONT_BASE = "https://raw.githubusercontent.com/google/fonts/" + FONT_COMMIT + "/ofl/notosanssc/"
FONT_SHA = "fb0637bafbcd804fe32152370a1225990745b4bc"
LICENSE_SHA = "1c9f43281b8f216c5461fe9ac729afbade7724e4"


def git_blob_sha(data):
    return hashlib.sha1(b"blob " + str(len(data)).encode() + b"\0" + data).hexdigest()


def download(url, expected_blob, destination):
    if destination.is_file() and git_blob_sha(destination.read_bytes()) == expected_blob:
        return
    for attempt in range(3):
        try:
            request = urllib.request.Request(url, headers={"User-Agent": "Phira-MP-iOS-build"})
            with urllib.request.urlopen(request, timeout=120) as response:
                data = response.read()
            if git_blob_sha(data) != expected_blob:
                raise ValueError("Downloaded resource does not match the pinned Git object")
            destination.parent.mkdir(parents=True, exist_ok=True)
            destination.write_bytes(data)
            return
        except Exception:
            if attempt == 2:
                raise
            time.sleep(2 ** attempt)


def info_plist(version, build):
    return {
        "CFBundleDevelopmentRegion": "en",
        "CFBundleDisplayName": "Phira MP",
        "CFBundleExecutable": "phira-main",
        "CFBundleIdentifier": BUNDLE_ID,
        "CFBundleInfoDictionaryVersion": "6.0",
        "CFBundleName": "Phira MP",
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": version,
        "CFBundleVersion": build,
        "LSRequiresIPhoneOS": True,
        "MinimumOSVersion": "13.0",
        "UILaunchStoryboardName": "LaunchScreen",
        "UIRequiredDeviceCapabilities": ["arm64"],
        "UIRequiresFullScreen": True,
        "UIStatusBarHidden": True,
        "UIUserInterfaceStyle": "Dark",
        "UISupportedInterfaceOrientations": ["UIInterfaceOrientationLandscapeLeft", "UIInterfaceOrientationLandscapeRight"],
        "UISupportedInterfaceOrientations~ipad": ["UIInterfaceOrientationLandscapeLeft", "UIInterfaceOrientationLandscapeRight"],
        "UIFileSharingEnabled": True,
        "LSSupportsOpeningDocumentsInPlace": True,
        "CFBundleURLTypes": [{"CFBundleURLName": BUNDLE_ID, "CFBundleURLSchemes": ["phira"]}],
        "CFBundleDocumentTypes": [{"CFBundleTypeName": "Phira chart archive", "LSHandlerRank": "Alternate", "LSItemContentTypes": ["public.zip-archive"]}],
    }


def prepare():
    assets = ROOT / "assets"
    download(FONT_BASE + "NotoSansSC%5Bwght%5D.ttf", FONT_SHA, assets / "font.ttf")
    download(FONT_BASE + "OFL.txt", LICENSE_SHA, assets / "licenses/OFL-NotoSansSC.txt")
    shutil.copyfile(assets / "abstract.jpg", assets / "background.jpg")
    shutil.copyfile(ROOT / "LICENSE", assets / "licenses/GPL-3.0.txt")
    version = re.search(r'^version\s*=\s*"([0-9.]+)"', (ROOT / "Cargo.toml").read_text(), re.M).group(1)
    sha = os.environ.get("GITHUB_SHA", "local")
    repository = os.environ.get("GITHUB_REPOSITORY", "Chenwei1145/phira")
    source_url = "https://github.com/" + repository + "/tree/" + sha
    (assets / "licenses/SOURCE.txt").write_text(
        "Unofficial Phira MP build. Modified from TeamFlos/phira.\n"
        "Source and build scripts for this version: " + source_url + "\n"
        "Code license: GPL-3.0-only. Font: Noto Sans SC, SIL Open Font License 1.1.\n"
        "The background is the repository's existing abstract.jpg.\n", encoding="utf-8")
    build = ROOT / "build"
    build.mkdir(exist_ok=True)
    (build / "Info.plist").write_bytes(plistlib.dumps(info_plist(version, os.environ.get("GITHUB_RUN_NUMBER", "1"))))
    provenance = {"repository": repository, "commit": sha, "source_url": source_url, "version": version,
                  "bundle_id": BUNDLE_ID, "display_name": "Phira MP", "developer_signed": False,
                  "font_source": FONT_BASE, "font_git_blob": FONT_SHA,
                  "font_sha256": hashlib.sha256((assets / "font.ttf").read_bytes()).hexdigest(),
                  "features": ["video", "chat"], "background_source": "assets/abstract.jpg"}
    (build / "provenance.json").write_text(json.dumps(provenance, indent=2), encoding="utf-8")
    print("Prepared iOS Info.plist, pinned CJK font, background and license notices: PASS")


def macho_device_info(data):
    if len(data) < 32:
        raise ValueError("Truncated Mach-O header")
    magic, cpu, _, kind, ncmds, _, _, _ = struct.unpack_from("<8I", data)
    if magic != 0xFEEDFACF or cpu != 0x0100000C or kind != 2 or ncmds > 4096:
        raise ValueError("Expected an arm64 Mach-O executable")
    offset = 32
    for _ in range(ncmds):
        if offset + 8 > len(data):
            raise ValueError("Truncated Mach-O load command")
        cmd, size = struct.unpack_from("<2I", data, offset)
        if size < 8 or offset + size > len(data):
            raise ValueError("Invalid Mach-O load command size")
        if cmd == 0x32:
            platform, minimum, sdk = struct.unpack_from("<3I", data, offset + 8)
            if platform != 2:
                raise ValueError("Binary is not for an iOS device")
            version = ".".join(str(x) for x in (minimum >> 16, (minimum >> 8) & 255, minimum & 255))
            return {"architecture": "arm64", "platform": "iOS device", "minimum_os": version, "sdk_raw": sdk}
        offset += size
    raise ValueError("iOS LC_BUILD_VERSION was not found")


def package(app, output):
    app = app.resolve()
    info = plistlib.loads((app / "Info.plist").read_bytes())
    if info.get("CFBundleIdentifier") != BUNDLE_ID or info.get("CFBundleExecutable") != "phira-main":
        raise ValueError("Unexpected bundle identity or executable")
    binary = app / info["CFBundleExecutable"]
    if not os.access(binary, os.X_OK):
        raise ValueError("App executable lacks execute permission")
    report = macho_device_info(binary.read_bytes())
    if report["minimum_os"] != "13.0.0":
        raise ValueError("Device binary minimum OS differs from the app's iOS 13 setting")
    for rel in ("assets/font.ttf", "assets/background.jpg", "assets/phigros.ttf", "assets/bold.ttf", "assets/back.png",
                "assets/respack/info.yml", "assets/licenses/GPL-3.0.txt", "assets/licenses/OFL-NotoSansSC.txt", "assets/licenses/SOURCE.txt"):
        if not (app / rel).is_file() or (app / rel).stat().st_size == 0:
            raise ValueError("Missing bundled resource: " + rel)
    if git_blob_sha((app / "assets/font.ttf").read_bytes()) != FONT_SHA:
        raise ValueError("Bundled font differs from pinned source")
    if (app / "embedded.mobileprovision").exists() or (app / "_CodeSignature").exists():
        raise ValueError("Expected an app without developer provisioning/signing")
    dependencies = subprocess.check_output(["otool", "-L", str(binary)], text=True)
    for line in dependencies.splitlines()[1:]:
        library = line.strip().split(" (", 1)[0]
        if library and not library.startswith(("/System/Library/", "/usr/lib/")):
            raise ValueError("Unexpected non-system dynamic library: " + library)
    output = output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    ipa = output / "Phira-MP-ios-arm64-unsigned.ipa"
    with tempfile.TemporaryDirectory(prefix="phira-ipa-") as temporary:
        payload = Path(temporary) / "Payload"
        payload.mkdir()
        subprocess.run(["ditto", str(app), str(payload / "Phira.app")], check=True)
        subprocess.run(["ditto", "-c", "-k", "--keepParent", str(payload), str(ipa)], check=True)
    with zipfile.ZipFile(ipa) as archive:
        if archive.testzip() is not None:
            raise ValueError("IPA ZIP integrity check failed")
        if archive.read("Payload/Phira.app/phira-main") != binary.read_bytes():
            raise ValueError("Packaged executable differs from the compiled binary")
        if plistlib.loads(archive.read("Payload/Phira.app/Info.plist"))["CFBundleIdentifier"] != BUNDLE_ID:
            raise ValueError("Packaged Info.plist mismatch")
    report.update(json.loads((ROOT / "build/provenance.json").read_text()))
    report.update({"ipa": ipa.name, "ipa_bytes": ipa.stat().st_size,
                   "ipa_sha256": hashlib.sha256(ipa.read_bytes()).hexdigest(),
                   "binary_sha256": hashlib.sha256(binary.read_bytes()).hexdigest(), "zip_integrity": "PASS",
                   "dynamic_libraries": dependencies, "installation": "Sign this IPA before installing on an iPhone or iPad."})
    (output / "verification.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    (output / "SHA256SUMS.txt").write_text(report["ipa_sha256"] + "  " + ipa.name + "\n", encoding="utf-8")
    (output / "INSTALL.txt").write_text("Phira MP - unofficial iOS arm64 build\nThis IPA is not developer-signed. Sign it before installation.\nSource: " + report["source_url"] + "\n", encoding="utf-8")
    print(json.dumps(report, indent=2))


class PackagingTests(unittest.TestCase):
    def binary(self, platform=2, cpu=0x0100000C):
        return struct.pack("<8I", 0xFEEDFACF, cpu, 0, 2, 1, 24, 0, 0) + struct.pack("<6I", 0x32, 24, platform, 13 << 16, 26 << 16, 0)

    def test_real_device_header(self):
        self.assertEqual(macho_device_info(self.binary())["minimum_os"], "13.0.0")

    def test_rejects_simulator(self):
        with self.assertRaises(ValueError):
            macho_device_info(self.binary(platform=7))

    def test_rejects_wrong_architecture(self):
        with self.assertRaises(ValueError):
            macho_device_info(self.binary(cpu=0x01000007))

    def test_rejects_truncated_binary(self):
        with self.assertRaises(ValueError):
            macho_device_info(b"not a binary")

    def test_metadata_roundtrip(self):
        value = plistlib.loads(plistlib.dumps(info_plist("0.8.3", "1")))
        self.assertEqual(value["CFBundleIdentifier"], BUNDLE_ID)
        self.assertEqual(value["CFBundleExecutable"], "phira-main")
        self.assertTrue(value["LSRequiresIPhoneOS"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("prepare", "package", "self-test"))
    parser.add_argument("--app", type=Path)
    parser.add_argument("--output", type=Path, default=Path("dist"))
    args = parser.parse_args()
    if args.action == "prepare":
        prepare()
    elif args.action == "package":
        if args.app is None:
            parser.error("package requires --app")
        package(args.app, args.output)
    else:
        unittest.main(argv=["ios_package.py"], verbosity=2)
