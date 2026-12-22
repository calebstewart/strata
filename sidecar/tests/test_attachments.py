"""A prompt's attachments: content blocks made into the SDK's, images read
only from the staging directory and within the cap."""

from __future__ import annotations

import base64
import os
import tempfile
import unittest

from strata_sidecar import attachments
from strata_sidecar.core import RpcError

PNG = b"\x89PNG\r\n\x1a\n" + b"\x01" * 32


class ContentTest(unittest.TestCase):
    def setUp(self) -> None:
        self.dir = tempfile.TemporaryDirectory()
        self.staging = os.path.join(self.dir.name, "attachments")
        os.makedirs(self.staging)
        self.image = os.path.join(self.staging, "a" * 32)
        with open(self.image, "wb") as f:
            f.write(PNG)

    def tearDown(self) -> None:
        self.dir.cleanup()

    def test_images_are_read_from_the_staging_directory(self) -> None:
        params = {
            "content": [
                {"type": "text", "text": "look"},
                {"type": "image", "path": self.image, "media_type": "image/png"},
            ]
        }
        self.assertEqual(
            attachments.content(params, self.staging),
            [
                {"type": "text", "text": "look"},
                {
                    "type": "image",
                    "source": {
                        "type": "base64",
                        "media_type": "image/png",
                        "data": base64.b64encode(PNG).decode(),
                    },
                },
            ],
        )
        self.assertIsNone(attachments.content({}, self.staging))

    def test_the_prompt_goes_first_and_text_files_are_read_into_their_marker(self) -> None:
        log = os.path.join(self.staging, "e" * 32)
        with open(log, "w", encoding="utf-8") as f:
            f.write("line 1\nline 2")
        params = {
            "content": [
                {"type": "text_file", "path": log, "open": '<attachment name="a.log" bytes="13">'},
                {"type": "text", "text": '<attachment name="b.bin" path="/x/b.bin" bytes="9"/>'},
            ]
        }
        self.assertEqual(
            attachments.content(params, self.staging, "look"),
            [
                {"type": "text", "text": "look"},
                {"type": "text", "text": '<attachment name="a.log" bytes="13">\nline 1\nline 2\n</attachment>'},
                {"type": "text", "text": '<attachment name="b.bin" path="/x/b.bin" bytes="9"/>'},
            ],
        )
        # No text: the attachments alone.
        self.assertEqual(len(attachments.content(params, self.staging, "  ")), 2)
        # Not UTF-8, over the cap, or without its marker: refused.
        bad = os.path.join(self.staging, "f" * 32)
        with open(bad, "wb") as f:
            f.write(b"\xff\xfe")
        big = os.path.join(self.staging, "9" * 32)
        with open(big, "w", encoding="utf-8") as f:
            f.write("x" * (attachments.MAX_TEXT_BYTES + 1))
        for block in (
            {"type": "text_file", "path": bad, "open": "<attachment >"},
            {"type": "text_file", "path": big, "open": "<attachment >"},
            {"type": "text_file", "path": log, "open": "</attachment>"},
            {"type": "text_file", "path": "/etc/passwd", "open": "<attachment >"},
        ):
            with self.assertRaises(RpcError, msg=repr(block)):
                attachments.content({"content": [block]}, self.staging)

    def test_nothing_outside_the_staging_directory_is_read(self) -> None:
        outside = os.path.join(self.dir.name, "secret.png")
        with open(outside, "wb") as f:
            f.write(PNG)
        link = os.path.join(self.staging, "b" * 32)
        os.symlink(outside, link)
        for path in (outside, link, os.path.join(self.staging, "..", "secret.png"), "/etc/passwd"):
            params = {"content": [{"type": "image", "path": path, "media_type": "image/png"}]}
            with self.assertRaises(RpcError, msg=path):
                attachments.content(params, self.staging)
        # No staging directory: no image.
        params = {"content": [{"type": "image", "path": self.image, "media_type": "image/png"}]}
        with self.assertRaises(RpcError):
            attachments.content(params, None)

    def test_what_cannot_be_sent_is_refused(self) -> None:
        big = os.path.join(self.staging, "c" * 32)
        with open(big, "wb") as f:
            f.write(PNG + b"\0" * attachments.MAX_IMAGE_BYTES)
        cases = [
            [{"type": "image", "path": big, "media_type": "image/png"}],
            [{"type": "image", "path": self.image, "media_type": "image/svg+xml"}],
            [{"type": "image", "path": os.path.join(self.staging, "d" * 32), "media_type": "image/png"}],
            [{"type": "document", "source": {}}],
            [{"type": "text", "text": 3}],
            [{"type": "image", "path": self.image, "media_type": "image/png"}] * (attachments.MAX_ATTACHMENTS + 1),
            [],
            "text",
        ]
        for content in cases:
            with self.assertRaises(RpcError, msg=repr(content)[:80]):
                attachments.content({"content": content}, self.staging)

    def test_what_was_attached_is_kept_as_strata_core_reads_it(self) -> None:
        params = {
            "attachments": [
                {"id": "x" * 32, "name": "shot.png", "kind": "image", "bytes": 40},
                {"name": "a.log", "kind": "text", "bytes": 3},
                {"name": "bad", "kind": "video", "bytes": 3},
                {"name": "bad", "kind": "file", "bytes": True},
                {"name": 4, "kind": "file", "bytes": 3},
                "nope",
            ]
        }
        self.assertEqual(
            attachments.sent(params),
            [
                {"id": "x" * 32, "name": "shot.png", "kind": "image", "bytes": 40},
                {"name": "a.log", "kind": "text", "bytes": 3},
            ],
        )
        self.assertEqual(attachments.sent({}), [])


if __name__ == "__main__":
    unittest.main()
