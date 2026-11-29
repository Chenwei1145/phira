"""Prepare, assemble and verify the standalone ARM64 Android build (stdlib only)."""
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import shutil
import struct
import subprocess
import tempfile
import unittest
import zipfile

ROOT = Path(__file__).resolve().parents[1]
APP_ID = "io.github.chenwei1145.phira.multiplayer"
REQUIRED_ASSETS = (
    "font.ttf", "background.jpg", "phigros.ttf", "bold.ttf", "back.png",
    "respack/info.yml", "licenses/GPL-3.0.txt", "licenses/OFL-NotoSansSC.txt", "licenses/SOURCE.txt",
)


def prepare():
    spec = importlib.util.spec_from_file_location("ios_resources", ROOT / "scripts/ios_package.py")
    resources = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(resources)
    assets = ROOT / "assets"
    resources.download(resources.FONT_BASE + "NotoSansSC%5Bwght%5D.ttf", resources.FONT_SHA, assets / "font.ttf")
    resources.download(resources.FONT_BASE + "OFL.txt", resources.LICENSE_SHA, assets / "licenses/OFL-NotoSansSC.txt")
    shutil.copyfile(assets / "abstract.jpg", assets / "background.jpg")
    shutil.copyfile(ROOT / "LICENSE", assets / "licenses/GPL-3.0.txt")
    shutil.copyfile(ROOT / "android/LICENSE-miniquad-MIT.txt", assets / "licenses/miniquad-MIT.txt")
    sha = os.environ.get("GITHUB_SHA", "local")
    repo = os.environ.get("GITHUB_REPOSITORY", "Chenwei1145/phira")
    version = re.search(r'^version\s*=\s*"([0-9.]+)"', (ROOT / "Cargo.toml").read_text(), re.M).group(1)
    provenance = {
        "repository": repo, "commit": sha, "source_url": "https://github.com/" + repo + "/tree/" + sha,
        "version": version, "application_id": APP_ID, "display_name": "Phira MP",
        "architecture": "arm64-v8a", "min_sdk": 23, "target_sdk": 35,
        "features": ["video", "chat"], "signature": "development/test certificate; not official",
        "font_source": resources.FONT_BASE, "font_git_blob": resources.FONT_SHA,
        "font_sha256": hashlib.sha256((assets / "font.ttf").read_bytes()).hexdigest(),
        "engine_java_source": "https://github.com/Mivik/prpr-miniquad/tree/138679c/java",
    }
    (assets / "licenses/SOURCE.txt").write_text(
        "Unofficial Phira MP development build. Modified from TeamFlos/phira.\n"
        "Source and build scripts: " + provenance["source_url"] + "\n"
        "Code: GPL-3.0-only. Font: Noto Sans SC, SIL OFL 1.1.\n"
        "Engine Java surface adapted from pinned prpr-miniquad 138679c, MIT license included.\n"
        "Background: existing assets/abstract.jpg. Not signed by the original developers.\n", encoding="utf-8")
    build = ROOT / "build/android"
    build.mkdir(parents=True, exist_ok=True)
    (build / "provenance.json").write_text(json.dumps(provenance, indent=2), encoding="utf-8")
    drawable = ROOT / "android/app/src/main/res/drawable"
    drawable.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(assets / "icon.png", drawable / "icon.png")
    (ROOT / "android/build-config.properties").write_text(
        "version.name=" + version + "\nversion.code=" + os.environ.get("GITHUB_RUN_NUMBER", "1") + "\n", encoding="utf-8")
    print("Prepared Android metadata, pinned CJK font, icon and license notices: PASS")


def aar_coordinate(relative):
    parts = Path(relative).parts
    if len(parts) < 4 or not parts[-1].endswith(".aar"):
        raise ValueError("Invalid Maven AAR path")
    return ".".join(parts[:-3]) + ":" + parts[-3] + ":" + parts[-2]


def maven():
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--format-version", "1",
        "--filter-platform", "aarch64-linux-android", "--manifest-path", "phira/Cargo.toml",
    ], cwd=ROOT))
    destinations = ROOT / "android/maven"
    destinations.mkdir(exist_ok=True)
    coordinates = {}
    for crate, name in (("inputbox-android", "inputbox"), ("rustls-platform-verifier-android", "verifier")):
        package = next(p for p in metadata["packages"] if p["name"] == crate)
        source = Path(package["manifest_path"]).parent / "maven"
        aars = list(source.rglob("*.aar"))
        if len(aars) != 1:
            raise ValueError("Expected one bundled AAR in " + str(source))
        coordinate = aar_coordinate(aars[0].relative_to(source))
        shutil.copytree(source, destinations, dirs_exist_ok=True)
        coordinates[name + ".coordinate"] = coordinate
    with (ROOT / "android/build-config.properties").open("a", encoding="utf-8") as stream:
        for key, value in coordinates.items():
            stream.write(key + "=" + value + "\n")
    print("Located Cargo.lock-synchronized inputbox and TLS verifier AARs:", json.dumps(coordinates))


def elf_info(data):
    if len(data) < 64 or data[:6] != b"\x7fELF\x02\x01":
        raise ValueError("Expected little-endian ELF64")
    kind, machine = struct.unpack_from("<HH", data, 16)
    if kind != 3 or machine != 183:
        raise ValueError("Expected Android AArch64 shared library")
    phoff = struct.unpack_from("<Q", data, 32)[0]
    phsize, phcount = struct.unpack_from("<HH", data, 54)
    if phsize != 56 or not 0 < phcount < 512 or phoff + phsize * phcount > len(data):
        raise ValueError("Invalid ELF program header table")
    alignments = []
    for index in range(phcount):
        ptype, _, offset, address, _, _, _, alignment = struct.unpack_from("<II6Q", data, phoff + phsize * index)
        if ptype == 1:
            if alignment < 16384 or offset % 16384 != address % 16384:
                raise ValueError("Native library is not 16 KiB page compatible")
            alignments.append(alignment)
    if not alignments:
        raise ValueError("ELF contains no load segments")
    return {"architecture": "AArch64", "load_segment_alignments": alignments}


def command(args):
    process = subprocess.run([str(x) for x in args], capture_output=True, text=True)
    if process.returncode:
        raise RuntimeError("Command failed: " + " ".join(map(str, args)) + "\n" + process.stdout + process.stderr)
    return {"command": [str(x) for x in args], "exit_code": process.returncode,
            "stdout": process.stdout, "stderr": process.stderr}


def verify(apk, output):
    apk = apk.resolve()
    sdk = Path(os.environ.get("ANDROID_HOME", os.environ.get("ANDROID_SDK_ROOT", "")))
    tools = sdk / "build-tools/35.0.0"
    results = [command([tools / "apksigner", "verify", "--verbose", "--print-certs", apk]),
               command([tools / "zipalign", "-c", "-P", "16", "-v", "4", apk])]
    badging = command([tools / "aapt", "dump", "badging", apk])
    results.append(badging)
    text = badging["stdout"]
    for expected in ("name='" + APP_ID + "'", "sdkVersion:'23'", "targetSdkVersion:'35'",
                     "application-label:'Phira MP'", "native-code: 'arm64-v8a'"):
        if expected not in text:
            raise ValueError("APK metadata mismatch: " + expected)
    tree = command([tools / "aapt", "dump", "xmltree", apk, "AndroidManifest.xml"])
    results.append(tree)
    if "moe.mivik.inputbox.InputBoxInitializer" not in tree["stdout"]:
        raise ValueError("Inputbox activity tracker is missing from merged manifest")
    libraries = {}
    with zipfile.ZipFile(apk) as archive:
        if archive.testzip() is not None:
            raise ValueError("APK ZIP integrity error")
        for resource in REQUIRED_ASSETS:
            if not archive.read("assets/" + resource):
                raise ValueError("Empty resource " + resource)
        for name in archive.namelist():
            if name.startswith("lib/") and name.endswith(".so"):
                if not name.startswith("lib/arm64-v8a/"):
                    raise ValueError("Unexpected ABI: " + name)
                libraries[name] = elf_info(archive.read(name))
        if "lib/arm64-v8a/libphira.so" not in libraries:
            raise ValueError("Phira native library missing")
        dex = b"".join(archive.read(n) for n in archive.namelist() if re.fullmatch(r"classes[0-9]*\.dex", n))
        if b"Lmoe/mivik/inputbox/InputBox;" not in dex or b"Lquad_native/QuadNative;" not in dex:
            raise ValueError("Required Android/JNI classes missing")
        native = archive.read("lib/arm64-v8a/libphira.so")
        for symbol in (b"JNI_OnLoad\0", b"Java_quad_1native_QuadNative_initializeContext\0",
                       b"Java_quad_1native_QuadNative_initializeEnvironment\0"):
            if symbol not in native:
                raise ValueError("Required JNI export missing: " + repr(symbol))
    output.mkdir(parents=True, exist_ok=True)
    destination = output / "Phira-MP-android-arm64-test.apk"
    shutil.copyfile(apk, destination)
    provenance = json.loads((ROOT / "build/android/provenance.json").read_text())
    report = {**provenance, "apk": destination.name, "bytes": destination.stat().st_size,
              "sha256": hashlib.sha256(destination.read_bytes()).hexdigest(), "libraries": libraries,
              "verification": results, "device_launch_tested": False,
              "signing_notice": "Test signature only. Future builds need the same key for in-place updates."}
    (output / "verification.json").write_text(json.dumps(report, indent=2), encoding="utf-8")
    (output / "SHA256SUMS.txt").write_text(report["sha256"] + "  " + destination.name + "\n", encoding="utf-8")
    (output / "README.txt").write_text(
        "Unofficial Phira MP Android test build; ARM64, Android 6.0+.\n"
        "Separate package ID; may coexist with the official app. Development signature, not official.\n"
        "Source: " + provenance["source_url"] + "\n"
        "Archive, manifest, JNI, resources, ARM64/16KiB ELF alignment and APK signature checked.\n"
        "Not launched on a physical phone. Future builds need the same signing key for updates.\n", encoding="utf-8")
    print("Signed ARM64 APK, metadata, resources, JNI and 16 KiB alignment: PASS")
    print(json.dumps({k: report[k] for k in ("apk", "bytes", "sha256", "commit")}))


class PackagingTests(unittest.TestCase):
    def fixture(self, alignment=16384, machine=183):
        data = bytearray(120)
        data[:6] = b"\x7fELF\x02\x01"
        struct.pack_into("<HH", data, 16, 3, machine)
        struct.pack_into("<Q", data, 32, 64)
        struct.pack_into("<HH", data, 54, 56, 1)
        struct.pack_into("<II6Q", data, 64, 1, 5, 0, 0, 0, 120, 120, alignment)
        return data

    def test_arm64_16k(self):
        self.assertEqual(elf_info(self.fixture())["architecture"], "AArch64")

    def test_reject_x86(self):
        with self.assertRaises(ValueError):
            elf_info(self.fixture(machine=62))

    def test_reject_4k_only(self):
        with self.assertRaises(ValueError):
            elf_info(self.fixture(alignment=4096))

    def test_reject_truncated(self):
        with self.assertRaises(ValueError):
            elf_info(b"\x7fELF")

    def test_maven_coordinate(self):
        self.assertEqual(aar_coordinate("moe/mivik/inputbox/0.1.4/inputbox-0.1.4.aar"), "moe.mivik:inputbox:0.1.4")

    def test_reject_maven_path(self):
        with self.assertRaises(ValueError):
            aar_coordinate("wrong.aar")

    def test_jni_startup_order(self):
        activity = (ROOT / "android/app/src/main/java/io/github/chenwei1145/phira/multiplayer/MainActivity.java").read_text()
        calls = ["QuadNative.initializeContext(this)", "QuadNative.initializeEnvironment()",
                 "QuadNative.setDataPath(", "QuadNative.setTempDir(", "QuadNative.activityOnCreate(this)"]
        positions = [activity.index(call) for call in calls]
        self.assertEqual(positions, sorted(positions))

    def test_native_activity_hooks(self):
        activity = (ROOT / "android/app/src/main/java/io/github/chenwei1145/phira/multiplayer/MainActivity.java").read_text()
        for name in ("copy", "openUrl", "chooseFile", "showExportDialog", "deleteUri"):
            self.assertIn("public void " + name + "(", activity)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("mode", choices=["prepare", "maven", "verify", "self-test"])
    parser.add_argument("--apk", type=Path)
    parser.add_argument("--output", type=Path, default=Path("dist/android"))
    options = parser.parse_args()
    if options.mode == "prepare":
        prepare()
    elif options.mode == "maven":
        maven()
    elif options.mode == "verify":
        if options.apk is None:
            parser.error("--apk required")
        verify(options.apk, options.output)
    else:
        unittest.main(argv=["android_package.py"], verbosity=2)
