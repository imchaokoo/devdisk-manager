import hashlib
import importlib.util
import pathlib
import tempfile
import unittest
from unittest.mock import patch
import subprocess
spec = importlib.util.spec_from_file_location("updater", pathlib.Path(__file__).with_name("update.py"))
u = importlib.util.module_from_spec(spec)
spec.loader.exec_module(u)

class Updates(unittest.TestCase):
    def test_versions_and_drafts(self):
        releases = [{"tag_name":"v0.6.0-preview.3","draft":False}, {"tag_name":"v9.0.0","draft":True}]
        self.assertEqual(u.select(releases,"0.6.0-preview.2")["tag_name"], "v0.6.0-preview.3")
        self.assertIsNone(u.select(releases, "0.6.0"))
        self.assertGreater(u.version("0.6.0"),u.version("0.6.0-preview.99"))

    def test_hash_failure_preserves_binary(self):
        with tempfile.TemporaryDirectory() as directory:
            binary=pathlib.Path(directory)/"devdisk-manager"
            binary.write_bytes(b"original")
            with self.assertRaises(ValueError):
                u.install(binary,b"bad","0"*64,"0.6.0")
            self.assertEqual(binary.read_bytes(),b"original")

    def test_install_and_rollback(self):
        for fail in [False,True]:
            with self.subTest(fail=fail), tempfile.TemporaryDirectory() as directory:
                binary=pathlib.Path(directory)/"devdisk-manager"
                binary.write_bytes(b"original")
                binary.chmod(0o755)
                def run(args, **kwargs):
                    if str(args[0])==str(binary) and fail:
                        raise subprocess.CalledProcessError(1,args)
                    return subprocess.CompletedProcess(args,0,"devdisk-manager 0.6.0\n","")
                with patch.object(u,"check_idle"), patch.object(u.subprocess,"run",side_effect=run):
                    if fail:
                        with self.assertRaises(subprocess.CalledProcessError):
                            u.install(binary,b"new",hashlib.sha256(b"new").hexdigest(),"v0.6.0")
                        self.assertEqual(binary.read_bytes(),b"original")
                    else:
                        backup=u.install(binary,b"new",hashlib.sha256(b"new").hexdigest(),"v0.6.0")
                        self.assertEqual(binary.read_bytes(),b"new")
                        self.assertEqual(backup.read_bytes(),b"original")

    def test_invalid_release_asset(self):
        with self.assertRaises(ValueError):
            u.asset_info({"assets":[{"name":u.ASSET,"digest":"sha256:"+"0"*64,"size":3,"browser_download_url":"https://example.com/x"}]})

if __name__=="__main__":
    unittest.main()
