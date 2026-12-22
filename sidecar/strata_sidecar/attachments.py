"""A prompt's attachments (#235): the `content` blocks strata-core sends with
`agent.host.prompt` and `agent.host.spawn`, made into the SDK's.

strata-core stages what the user attached in a private directory
(`$XDG_RUNTIME_DIR/strata/attachments`, agents/attachment.rs) and sends
the blocks with each image as the staged file's path, since the socket
refuses lines over 1 MiB and a screenshot is often bigger. Here each image
is read and put in as the SDK takes it (`{"type": "image", "source":
{"type": "base64", ...}}`), just before it is sent. Only a file in that
directory is read, and only up to the cap strata-core holds to.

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
MAX_ATTACHMENTS = 10
IMAGE_TYPES = frozenset({"image/png", "image/jpeg", "image/gif", "image/webp"})
KINDS = frozenset({"image", "text", "file"})
MAX_NAME = 200


def staging_dir() -> str | None:
    """Where strata-core stages attachments, if there is a runtime
    directory."""
    runtime = os.environ.get("XDG_RUNTIME_DIR")
    return os.path.join(runtime, "strata", "attachments") if runtime else None


def _image(block: dict[str, Any], staging: str | None) -> dict[str, Any]:
    path = block.get("path")
    media_type = block.get("media_type")
    if not isinstance(path, str) or media_type not in IMAGE_TYPES:
        raise RpcError(INVALID_PARAMS, "an image block needs a path and a media_type")
    if staging is None:
        raise RpcError(INVALID_PARAMS, "no staging directory: images cannot be sent")
    real = os.path.realpath(path)
    if os.path.dirname(real) != os.path.realpath(staging):
        raise RpcError(INVALID_PARAMS, f"{path} is not a staged attachment")
    try:
        with open(real, "rb") as f:
            data = f.read(MAX_IMAGE_BYTES + 1)
    except OSError as err:
        raise RpcError(INVALID_PARAMS, f"attachment {path} is gone: {err.strerror}") from err
    if len(data) > MAX_IMAGE_BYTES:
        raise RpcError(INVALID_PARAMS, f"attachment {path} is over the image cap")
    return {
        "type": "image",
        "source": {
            "type": "base64",
            "media_type": media_type,
            "data": base64.b64encode(data).decode("ascii"),
        },
    }


def content(params: dict[str, Any], staging: str | None) -> list[dict[str, Any]] | None:
    """The SDK's content blocks for `params["content"]`, or `None` without
    one. Text blocks pass as they are; image blocks are read from the
    staging directory. Anything else is refused. Blocking: call it in a
    thread."""
    value = params.get("content")
    if value is None:
        return None
    if not isinstance(value, list) or not value:
        raise RpcError(INVALID_PARAMS, "content must be a non-empty list of blocks")
    blocks: list[dict[str, Any]] = []
    images = 0
    for block in value:
        kind = block.get("type") if isinstance(block, dict) else None
        if kind == "text" and isinstance(block.get("text"), str):
            blocks.append({"type": "text", "text": block["text"]})
        elif kind == "image":
            images += 1
            if images > MAX_ATTACHMENTS:
                raise RpcError(INVALID_PARAMS, f"too many images (at most {MAX_ATTACHMENTS})")
            blocks.append(_image(block, staging))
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
