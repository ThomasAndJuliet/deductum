"""Exercise retries and verify that a bad download cannot replace an archive."""
from hashlib import sha256
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import socket
import subprocess
import tempfile
import threading
import unittest

SCRIPT = Path(__file__).resolve().with_name('download-verified.sh')
ARCHIVE = b'fixture archive'


class ArchiveServer(BaseHTTPRequestHandler):
    requests = 0

    def log_message(self, *args):
        pass

    def do_GET(self):
        type(self).requests += 1
        if self.requests == 1:
            self.connection.shutdown(socket.SHUT_RDWR)
            return
        self.send_response(200)
        self.end_headers()
        self.wfile.write(ARCHIVE)


class DownloadTest(unittest.TestCase):
    def test_retries_a_disconnect_and_keeps_the_archive_on_bad_checksum(self):
        with ThreadingHTTPServer(('127.0.0.1', 0), ArchiveServer) as server:
            thread = threading.Thread(target=server.serve_forever, daemon=True)
            thread.start()
            try:
                self.exercise_download(server.server_port)
            finally:
                server.shutdown()
                thread.join()

    def exercise_download(self, port):
        with tempfile.TemporaryDirectory() as directory:
            destination = Path(directory) / 'runtime.tar.gz'
            command = [SCRIPT, f'http://127.0.0.1:{port}/archive']
            subprocess.run([*command, sha256(ARCHIVE).hexdigest(), destination],
                           check=True, capture_output=True, timeout=10)
            self.assertEqual(ArchiveServer.requests, 2)
            self.assertEqual(destination.read_bytes(), ARCHIVE)
            rejected = subprocess.run([*command, '0' * 64, destination],
                                      capture_output=True, timeout=10)
            self.assertNotEqual(rejected.returncode, 0)
            self.assertEqual(destination.read_bytes(), ARCHIVE)
            self.assertEqual(list(Path(directory).iterdir()), [destination])


if __name__ == '__main__':
    unittest.main()
