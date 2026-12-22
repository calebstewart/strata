"""A prompt's attachments (#235): the `content` blocks strata-core sends with
`agent.host.prompt` and `agent.host.spawn`, made into the SDK's.

strata-core stages what the user attached in a private directory
(`$XDG_RUNTIME_DIR/strata/attachments`, agents/attachment.rs) and sends
the blocks with each staged file as its path, since the socket refuses
lines over 1 MiB and a screenshot (or a few text files) is often bigger.
Here, just before the prompt is sent, its text goes first, each image is
read and put in as the SDK takes it (`{"type": "image", "source":
{"type": "base64", ...}}`), and each text file (`text_file`) becomes a
text block inside its marker. Only a file in that directory is read, and
only up to the caps strata-core holds to.

`attachments` is what strata-core says was attached (name, kind, size,
staged id): kept with the queued prompt and reported back on attach, so a
prompt the session never took comes back to the reply box with them.
"""

from __future__ import annotations

import base64
import os
from typing import Any

from .core import INVALID_PARAMS, RpcError

# As strata-core holds to them (agents/attachment.rs): 5 MiB base64, the
# API's limit for one image; ten attachments a prompt.
MAX_IMAGE_BYTES = 5 * 1024 * 1024 // 4 * 3
MAX_TEXT_BYTES = 256 * 1024
MAX_ATTACHMENTS = 10
IMAGE_TYPES = frozenset({"image/png", "image/jpeg", "image/gif", "image/webp"})
KINDS = frozenset({"image", "text", "file"})
MAX_NAME = 200


def staging_dir() -> str | None:
    """Where strata-core stages attachments, if there is a runtime
    directory."""
    runtime = os.environ.get("XDG_RUNTIME_DIR")
    return os.path.join(runtime, "strata", "attachments") if runtime else None


def _staged(path: Any, staging: str | None, cap: int) -> bytes:
    """The staged file `path`, read whole: only one in `staging`, and at
    most `cap` bytes."""
    if not isinstance(path, str):
        raise RpcError(INVALID_PARAMS, "a staged block needs a path")
    if staging is None:
        raise RpcError(INVALID_PARAMS, "no staging directory: attachments cannot be sent")
    real = os.path.realpath(path)
    if os.path.dirname(real) != os.path.realpath(staging):
        raise RpcError(INVALID_PARAMS, f"{path} is not a staged attachment")
    try:
        with open(real, "rb") as f:
            data = f.read(cap + 1)
    except OSError as err:
        raise RpcError(INVALID_PARAMS, f"attachment {path} is gone: {err.strerror}") from err
    if len(data) > cap:
        raise RpcError(INVALID_PARAMS, f"attachment {path} is over its cap")
    return data


def _text_file(block: dict[str, Any], staging: str | None) -> dict[str, Any]:
    opening = block.get("open")
    if not isinstance(opening, str) or not opening.startswith("<attachment "):
        raise RpcError(INVALID_PARAMS, "a text_file block needs its marker's opening")
    data = _staged(block.get("path"), staging, MAX_TEXT_BYTES)
    try:
        contents = data.decode("utf-8")
    except UnicodeDecodeError as err:
        raise RpcError(INVALID_PARAMS, f"attachment {block.get('path')} is not UTF-8") from err
    # The contents as they are: the agent reads the file, not markup.
    return {"type": "text", "text": f"{opening}\n{contents}\n</attachment>"}


def _image(block: dict[str, Any], staging: str | None) -> dict[str, Any]:
    media_type = block.get("media_type")
    if media_type not in IMAGE_TYPES:
        raise RpcError(INVALID_PARAMS, "an image block needs a media_type the API takes")
    data = _staged(block.get("path"), staging, MAX_IMAGE_BYTES)
    return {
        "type": "image",
        "source": {
            "type": "base64",
            "media_type": media_type,
            "data": base64.b64encode(data).decode("ascii"),
        },
    }


def content(
    params: dict[str, Any], staging: str | None, prompt: str | None = None
) -> list[dict[str, Any]] | None:
    """The SDK's content blocks for `prompt` (its text, first, unless empty)
    and `params["content"]` (its attachments), or `None` without them. Text
    blocks pass as they are; image and text_file blocks are read from the
    staging directory. Anything else is refused. Blocking: call it in a
    thread."""
    value = params.get("content")
    if value is None:
        return None
    if not isinstance(value, list) or not value:
        raise RpcError(INVALID_PARAMS, "content must be a non-empty list of blocks")
    blocks: list[dict[str, Any]] = []
    if prompt and prompt.strip():
        blocks.append({"type": "text", "text": prompt})
    staged = 0
    for block in value:
        kind = block.get("type") if isinstance(block, dict) else None
        if kind in ("image", "text_file"):
            staged += 1
            if staged > MAX_ATTACHMENTS:
                raise RpcError(INVALID_PARAMS, f"too many attachments (at most {MAX_ATTACHMENTS})")
        if kind == "text" and isinstance(block.get("text"), str):
            blocks.append({"type": "text", "text": block["text"]})
        elif kind == "image":
            blocks.append(_image(block, staging))
        elif kind == "text_file":
            blocks.append(_text_file(block, staging))
        else:
            raise RpcError(INVALID_PARAMS, f"a content block of type {kind!r} cannot be sent")
    return blocks


def sent(params: dict[str, Any]) -> list[dict[str, Any]]:
    """What strata-core says was attached (`params["attachments"]`), kept
    as it reads it back (agents/live.rs `HostQueued`): anything malformed
    is dropped rather than refused, since it only labels the prompt."""
    value = params.get("attachments")
    if not isinstance(value, list):
        return []
    out: list[dict[str, Any]] = []
    for a in value[:MAX_ATTACHMENTS]:
        if not isinstance(a, dict):
            continue
        name, kind, size = a.get("name"), a.get("kind"), a.get("bytes")
        if not isinstance(name, str) or kind not in KINDS:
            continue
        if not isinstance(size, int) or isinstance(size, bool) or size < 0:
            continue
        entry: dict[str, Any] = {"name": name[:MAX_NAME], "kind": kind, "bytes": size}
        if isinstance(a.get("id"), str) and len(a["id"]) <= 64:
            entry["id"] = a["id"]
        out.append(entry)
    return out
