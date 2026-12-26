"""The host against a fake strata-core and a fake backend: the protocol
both ways, reconnecting, and what a session's end reports. Nothing here
starts Claude Code."""

from __future__ import annotations

import asyncio
import tempfile
import unittest
from pathlib import Path

from strata_sidecar import store_path
from strata_sidecar.core import INTERNAL_ERROR, INVALID_PARAMS, METHOD_NOT_FOUND, NOT_FOUND, RpcError
from strata_sidecar.host import MAX_QUEUED, Host, Sent, track_queued, track_task
from strata_sidecar.main import run

from .fakes import FakeBackend, FakeCore

RESULT = {"type": "result", "subtype": "success", "is_error": False, "result": "Done."}


class HostTest(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self) -> None:
        self.dir = tempfile.TemporaryDirectory()
        self.path = Path(self.dir.name) / "core.sock"
        self.core = FakeCore(self.path)
        await self.core.start()
        self.backend = FakeBackend()
        self.host = Host(self.backend)
        self.stop = asyncio.Event()
        self.runner = asyncio.create_task(run(self.host, self.path, self.stop))
        self.assertEqual(
            await self.core.next(), ("agent.host.attach", {"sessions": [], "features": ["attachments", "hold", "move"]})
        )

    async def asyncTearDown(self) -> None:
        self.stop.set()
        await asyncio.wait_for(self.runner, 5)
        await self.host.stop_all()
        await self.core.stop()
        self.dir.cleanup()

    async def spawn(self, session: str = "s1", prompt: str | None = "fix it", **extra):
        params = {"session": session, "cwd": "/src/x", "prompt": prompt, "resume": False, **extra}
        return await self.core.call("agent.host.spawn", params)

    async def test_a_session_is_spawned_and_reports_in_order(self) -> None:
        reply = await self.spawn()
        self.assertEqual(reply["result"], {})
        (session,) = self.backend.sessions
        self.assertEqual((session.session, session.cwd, session.resume), ("s1", "/src/x", False))
        self.assertEqual(session.prompts, ["fix it"])
        self.assertTrue(self.host.sessions["s1"].busy)

        messages = [
            {"type": "system", "subtype": "init"},
            {"type": "assistant", "content": [{"type": "text", "text": "On it."}]},
            RESULT,
        ]
        for m in messages:
            session.say(m)
        for m in messages:
            self.assertEqual(await self.core.next(), ("agent.host.message", {"session": "s1", "message": m}))
        self.assertFalse(self.host.sessions["s1"].busy)
        self.assertEqual(self.host.sessions["s1"].last_result, RESULT)

        # A follow-up, an interrupt, then a stop: no report of its end.
        self.assertEqual((await self.core.call("agent.host.prompt", {"session": "s1", "prompt": "more"}))["result"], {})
        self.assertEqual(session.prompts, ["fix it", "more"])
        await self.core.call("agent.host.interrupt", {"session": "s1"})
        self.assertEqual(session.interrupts, 1)
        await self.core.call("agent.host.stop", {"session": "s1"})
        self.assertTrue(session.closed)
        self.assertEqual(self.host.sessions, {})
        # Stopping again is no error; prompting a closed session is.
        self.assertEqual((await self.core.call("agent.host.stop", {"session": "s1"}))["result"], {})
        reply = await self.core.call("agent.host.prompt", {"session": "s1", "prompt": "x"})
        self.assertEqual(reply["error"]["code"], NOT_FOUND)
        self.assertTrue(self.core.received.empty())

    async def test_a_spawn_of_an_open_session_only_prompts_it(self) -> None:
        await self.spawn(prompt=None)
        await self.spawn(prompt="again", resume=True)
        (session,) = self.backend.sessions
        self.assertEqual(session.prompts, ["again"])

    async def test_long_messages_are_cut_and_flagged(self) -> None:
        await self.spawn()
        (session,) = self.backend.sessions
        call = {"type": "tool_use", "id": "toolu_1", "name": "Write", "input": {"content": "x" * 10_000}}
        session.say({"type": "assistant", "content": [call]})
        method, params = await self.core.next()
        self.assertEqual((method, params["truncated"]), ("agent.host.message", True))
        self.assertEqual(len(params["message"]["content"][0]["input"]["content"]), 4097)
        # Short ones go as they are, with no flag.
        session.say({"type": "assistant", "content": []})
        self.assertNotIn("truncated", (await self.core.next())[1])

    async def test_a_session_that_ends_by_itself_is_reported(self) -> None:
        await self.spawn()
        self.backend.sessions[0].die("Claude Code exited with status 1")
        self.assertEqual(
            await self.core.next(),
            ("agent.host.closed", {"session": "s1", "error": "Claude Code exited with status 1"}),
        )
        self.assertEqual(self.host.sessions, {})

    async def test_errors(self) -> None:
        self.backend.fail = "claude: command not found"
        reply = await self.spawn()
        self.assertIn("claude: command not found", reply["error"]["message"])
        reply = await self.core.call("agent.host.spawn", {"session": "", "cwd": "/x"})
        self.assertEqual(reply["error"]["code"], INVALID_PARAMS)
        reply = await self.core.call("agent.host.nope", {})
        self.assertEqual(reply["error"]["code"], METHOD_NOT_FOUND)
        self.assertEqual(self.host.sessions, {})

    async def test_a_core_restart_reattaches_with_the_open_sessions(self) -> None:
        await self.spawn("s1")
        await self.spawn("s2")
        s1, s2 = self.backend.sessions
        s2.say(RESULT)
        await self.core.next()

        await self.core.stop()
        # Said while strata-core is away: dropped, but the attach carries it.
        s1.say(RESULT)
        await asyncio.sleep(0.1)
        await self.core.start()
        method, params = await self.core.next()
        self.assertEqual(method, "agent.host.attach")
        self.assertEqual(
            sorted(params["sessions"], key=lambda s: s["session"]),
            [
                {"session": "s1", "busy": False, "lastResult": RESULT, "requests": [], "commands": [], "tasks": [], "queued": []},
                {"session": "s2", "busy": False, "lastResult": RESULT, "requests": [], "commands": [], "tasks": [], "queued": []},
            ],
        )
        # The sessions kept running throughout.
        self.assertFalse(s1.closed or s2.closed)

    async def test_slash_commands_are_reported_when_they_change(self) -> None:
        self.backend.commands = [
            {"name": "compact", "description": "Clear history but keep a summary", "hint": "[focus]"},
            {"name": "review-pr", "description": "Review a pull request", "hint": ""},
        ]
        await self.spawn(prompt=None)
        (session,) = self.backend.sessions
        method, params = await self.core.next()
        self.assertEqual(method, "agent.host.commands")
        self.assertEqual(
            params,
            {
                "session": "s1",
                "commands": [
                    {"name": "compact", "description": "Clear history but keep a summary", "hint": "[focus]", "kind": None},
                    {"name": "review-pr", "description": "Review a pull request", "hint": "", "kind": None},
                ],
            },
        )

        # The init message says which are skills, adds commands the server
        # info did not describe, and leaves out the terminal's.
        init = {
            "type": "system",
            "subtype": "init",
            "data": {
                "slash_commands": ["compact", "review-pr", "exit", "cost", "tools:lint"],
                "skills": ["review-pr", "tools:lint"],
                "terminal_slash_commands": ["exit"],
            },
        }
        session.say(init)
        self.assertEqual((await self.core.next())[0], "agent.host.message")
        method, params = await self.core.next()
        self.assertEqual(method, "agent.host.commands")
        self.assertEqual(
            [(c["name"], c["kind"]) for c in params["commands"]],
            [("compact", "builtin"), ("cost", "builtin"), ("review-pr", "skill"), ("tools:lint", "plugin")],
        )
        # The same again next turn: nothing new to report.
        session.say(init)
        session.say(RESULT)
        self.assertEqual((await self.core.next())[0], "agent.host.message")
        self.assertEqual((await self.core.next())[1]["message"], RESULT)
        self.assertTrue(self.core.received.empty())

        # A reattach carries them.
        await self.core.stop()
        await self.core.start()
        method, params = await self.core.next()
        self.assertEqual(method, "agent.host.attach")
        self.assertEqual(len(params["sessions"][0]["commands"]), 4)

    async def test_a_refused_attach_is_retried(self) -> None:
        await self.core.stop()
        self.core.errors["agent.host.attach"] = {"code": INVALID_PARAMS, "message": "another agent host is attached already"}
        await self.core.start()
        self.assertEqual((await self.core.next())[0], "agent.host.attach")
        del self.core.errors["agent.host.attach"]
        self.assertEqual((await self.core.next())[0], "agent.host.attach")

    async def test_the_attach_says_which_build_this_is(self) -> None:
        await self.reattach(Host(self.backend, build="/nix/store/abc-strata-sidecar-0.1.0"))
        self.assertEqual(
            await self.core.next(),
            (
                "agent.host.attach",
                {"sessions": [], "features": ["attachments", "hold", "move"], "build": "/nix/store/abc-strata-sidecar-0.1.0"},
            ),
        )

    async def test_an_older_core_is_attached_without_the_features(self) -> None:
        self.core.errors_once["agent.host.attach"] = {
            "code": INVALID_PARAMS,
            "message": "unknown field `features`, expected `sessions` or `build`",
        }
        await self.reattach(Host(self.backend))
        self.assertIn("features", (await self.core.next())[1])
        self.assertEqual(await self.core.next(), ("agent.host.attach", {"sessions": []}))

    async def test_an_older_core_is_attached_without_the_build(self) -> None:
        self.core.errors_once["agent.host.attach"] = {
            "code": INVALID_PARAMS,
            "message": "unknown field `build`, expected `sessions`",
        }
        await self.reattach(Host(self.backend, build="/nix/store/abc-strata-sidecar-0.1.0"))
        self.assertIn("build", (await self.core.next())[1])
        self.assertEqual(await self.core.next(), ("agent.host.attach", {"sessions": []}))
        # Attached: it answers strata-core.
        self.assertEqual((await self.spawn())["result"], {})

    async def test_an_older_core_is_attached_without_the_tasks(self) -> None:
        await self.spawn(prompt=None)
        await self.core.stop()
        # It refuses the sessions' new field first: the build goes too.
        self.core.errors_once["agent.host.attach"] = {
            "code": INVALID_PARAMS,
            "message": "unknown field `tasks`, expected one of `session`, `busy`",
        }
        self.host._build = "/nix/store/abc-strata-sidecar-0.1.0"
        await self.core.start()
        self.assertIn("tasks", (await self.core.next())[1]["sessions"][0])
        method, params = await self.core.next()
        self.assertEqual(method, "agent.host.attach")
        self.assertNotIn("build", params)
        self.assertNotIn("tasks", params["sessions"][0])
        self.assertNotIn("queued", params["sessions"][0])

    async def test_a_prompt_with_a_uuid_is_queued_until_claude_code_is_done_with_it(self) -> None:
        await self.spawn(uuid="u1")
        (session,) = self.backend.sessions
        reply = await self.core.call(
            "agent.host.prompt",
            {"session": "s1", "prompt": "and this\n\n<design-notes/>", "uuid": "u2", "text": "and this"},
        )
        self.assertEqual(reply["result"], {})
        # Sent whole; kept as the user wrote it.
        self.assertEqual(session.prompts[-1], "and this\n\n<design-notes/>")
        self.assertEqual(session.uuids, ["u1", "u2"])
        queued = self.host.sessions["s1"].queued
        self.assertEqual(list(queued), ["u1", "u2"])
        self.assertEqual((queued["u2"]["prompt"], queued["u2"]["taken"]), ("and this", False))

        def lifecycle(uuid: str, state: str) -> dict:
            return {"type": "command_lifecycle", "command_uuid": uuid, "state": state}

        for m in (lifecycle("u1", "started"), lifecycle("u1", "completed"), lifecycle("u2", "queued")):
            session.say(m)
            # Forwarded as any message is.
            self.assertEqual(await self.core.next(), ("agent.host.message", {"session": "s1", "message": m}))
        self.assertEqual(list(queued), ["u2"])

        # Reported when strata-core attaches again.
        await self.core.stop()
        await self.core.start()
        method, params = await self.core.next()
        self.assertEqual(method, "agent.host.attach")
        (reported,) = params["sessions"][0]["queued"]
        self.assertEqual(
            {k: v for k, v in reported.items() if k != "sentAt"},
            {"uuid": "u2", "prompt": "and this", "taken": False, "truncated": False},
        )

        # Withdrawn: gone at once. Claude Code had taken it: kept.
        reply = await self.core.call("agent.host.cancel", {"session": "s1", "uuid": "u2"})
        self.assertEqual(reply["result"], {"cancelled": True})
        self.assertEqual((session.cancelled, dict(queued)), (["u2"], {}))
        session.cancels = False
        await self.core.call("agent.host.prompt", {"session": "s1", "prompt": "late", "uuid": "u3"})
        reply = await self.core.call("agent.host.cancel", {"session": "s1", "uuid": "u3"})
        self.assertEqual(reply["result"], {"cancelled": False})
        self.assertEqual(list(queued), ["u3"])
        # A session that is not open has nothing to cancel.
        reply = await self.core.call("agent.host.cancel", {"session": "nope", "uuid": "u3"})
        self.assertEqual(reply["error"]["code"], NOT_FOUND)

    async def test_attachments_go_as_content_and_stay_with_the_queued_prompt(self) -> None:
        staging = Path(self.dir.name) / "attachments"
        staging.mkdir()
        image = staging / ("a" * 32)
        image.write_bytes(b"\x89PNG\r\n\x1a\nxyz")
        self.host._staging = str(staging)
        attached = [{"id": "a" * 32, "name": "shot.png", "kind": "image", "bytes": 11}]
        content = [
            {"type": "text", "text": "<attachment name=\"shot.png\" type=\"image/png\" bytes=\"11\"/>"},
            {"type": "image", "path": str(image), "media_type": "image/png"},
        ]
        # An image alone, at spawn: no text.
        reply = await self.spawn(prompt="", uuid="u1", content=content, attachments=attached)
        # (Its text, when there is some, goes first: see the next prompt.)
        self.assertEqual(reply["result"], {})
        (session,) = self.backend.sessions
        self.assertEqual(session.prompts, [""])
        (sent,) = session.contents
        assert sent is not None
        self.assertEqual(sent[1]["source"]["media_type"], "image/png")
        self.assertNotIn("path", sent[1])
        self.assertEqual(self.host.sessions["s1"].queued["u1"]["attachments"], attached)
        # Text and a text file: the text first, then the file inside its
        # marker, read from the staging directory.
        log = staging / ("b" * 32)
        log.write_text("error[E0599]")
        reply = await self.core.call(
            "agent.host.prompt",
            {
                "session": "s1",
                "prompt": "why?",
                "content": [{"type": "text_file", "path": str(log), "open": '<attachment name="a.log" bytes="12">'}],
            },
        )
        self.assertEqual(reply["result"], {})
        self.assertEqual(
            session.contents[-1],
            [
                {"type": "text", "text": "why?"},
                {"type": "text", "text": '<attachment name="a.log" bytes="12">\nerror[E0599]\n</attachment>'},
            ],
        )
        self.assertEqual(session.prompts[-1], "why?")
        # Without content, an empty prompt is still refused.
        reply = await self.core.call("agent.host.prompt", {"session": "s1", "prompt": ""})
        self.assertEqual(reply["error"]["code"], INVALID_PARAMS)
        # One outside the staging directory is refused, and nothing is sent.
        bad = [{"type": "image", "path": "/etc/passwd", "media_type": "image/png"}]
        reply = await self.core.call(
            "agent.host.prompt", {"session": "s1", "prompt": "x", "uuid": "u2", "content": bad}
        )
        self.assertEqual(reply["error"]["code"], INVALID_PARAMS)
        self.assertEqual(len(session.prompts), 2)
        self.assertNotIn("u2", self.host.sessions["s1"].queued)

    async def queue_three(self):
        """A session with three prompts waiting: u1 (taken, the turn), then
        u2, u3, u4 queued behind it."""
        await self.spawn(uuid="u1")
        (session,) = self.backend.sessions
        queued = self.host.sessions["s1"].queued
        queued["u1"]["taken"] = True
        await self.core.call(
            "agent.host.prompt",
            {"session": "s1", "prompt": "and this\n\n<design-notes/>", "uuid": "u2", "text": "and this"},
        )
        for u in ("u3", "u4"):
            await self.core.call("agent.host.prompt", {"session": "s1", "prompt": u, "uuid": u})
        return session, self.host.sessions["s1"]

    async def test_a_held_prompt_is_edited_and_sent_again_in_its_place(self) -> None:
        session, hosted = await self.queue_three()
        reply = await self.core.call("agent.host.hold", {"session": "s1", "uuid": "u2"})
        self.assertEqual(reply["result"], {"held": True, "uuids": ["u2", "u3", "u4"]})
        # Withdrawn newest first, so none overtakes the one held.
        self.assertEqual(session.cancelled, ["u4", "u3", "u2"])
        # Their `cancelled` keeps them, held, as attach reports them.
        cancelled = {"type": "command_lifecycle", "command_uuid": "u3", "state": "cancelled"}
        session.say(cancelled)
        await self.core.next()
        self.assertEqual([e.get("held", False) for e in hosted.queued.values()], [False, True, True, True])
        # Held again: nothing more is withdrawn.
        reply = await self.core.call("agent.host.hold", {"session": "s1", "uuid": "u3"})
        self.assertEqual(reply["result"]["held"], True)
        self.assertEqual(len(session.cancelled), 3)
        # A prompt sent meanwhile waits behind them, unsent.
        reply = await self.core.call("agent.host.prompt", {"session": "s1", "prompt": "u5", "uuid": "u5"})
        self.assertEqual(reply["result"], {"held": True})
        self.assertEqual(session.uuids, ["u1", "u2", "u3", "u4"])

        sent = len(session.prompts)
        reply = await self.core.call("agent.host.release", {"session": "s1", "uuid": "u2", "text": "and that"})
        renamed = reply["result"]["renamed"]
        self.assertEqual([r["old"] for r in renamed], ["u2", "u3", "u4", "u5"])
        new = [r["new"] for r in renamed]
        self.assertEqual(len(set(new) | {"u2", "u3", "u4", "u5"}), 8)
        # In order, under new uuids; the notes strata-core added stay.
        self.assertEqual(session.prompts[sent:], ["and that\n\n<design-notes/>", "u3", "u4", "u5"])
        self.assertEqual(session.uuids[sent:], new)
        self.assertEqual(list(hosted.queued), ["u1", *new])
        self.assertEqual(hosted.queued[new[0]]["prompt"], "and that")
        self.assertFalse(any(e.get("held") for e in hosted.queued.values()))
        # Nothing held now.
        reply = await self.core.call("agent.host.release", {"session": "s1", "uuid": new[0]})
        self.assertEqual(reply["error"]["code"], NOT_FOUND)

    async def test_an_edit_swaps_the_session_references(self) -> None:
        await self.spawn(uuid="u1")
        (session,) = self.backend.sessions
        hosted = self.host.sessions["s1"]
        hosted.queued["u1"]["taken"] = True
        ref_a = '<strata-session-ref branch="a" agent="claude-code:a" title="A" state="idle">\n@session:a is A.\n</strata-session-ref>'
        ref_b = '<strata-session-ref branch="b" agent="claude-code:b" title="B" state="idle">\n@session:b is B.\n</strata-session-ref>'
        prompt = "ask @session:a\n\n<design-notes/>\n\n" + ref_a
        await self.core.call(
            "agent.host.prompt", {"session": "s1", "prompt": prompt, "uuid": "u2", "text": "ask @session:a"}
        )
        await self.core.call("agent.host.hold", {"session": "s1", "uuid": "u2"})
        reply = await self.core.call(
            "agent.host.release", {"session": "s1", "uuid": "u2", "text": "ask @session:b", "refs": ref_b}
        )
        self.assertNotIn("error", reply["result"])
        # The notes stay; the old reference goes, the new one comes.
        self.assertEqual(session.prompts[-1], "ask @session:b\n\n<design-notes/>\n\n" + ref_b)
        # Without refs, an edit keeps what was added as it was.
        sent = Sent(prompt, "ask @session:a")
        self.assertEqual(sent.edited("x").prompt, "x\n\n<design-notes/>\n\n" + ref_a)
        self.assertEqual(sent.edited("x", "").prompt, "x\n\n<design-notes/>")
        self.assertEqual(Sent("ask\n\n" + ref_a, "ask").edited("now", "").prompt, "now")

    async def test_a_prompt_taken_before_it_is_held_is_not_held(self) -> None:
        session, hosted = await self.queue_three()
        # Claude Code took up to u3 while the withdrawals were on their way.
        session.refuses = {"u3"}
        reply = await self.core.call("agent.host.hold", {"session": "s1", "uuid": "u2"})
        result = reply["result"]
        self.assertEqual(result["held"], False)
        self.assertEqual(result["uuids"], [])
        self.assertEqual(session.cancelled, ["u4", "u3"])
        # u4 was out of the queue: sent again, once, after the others.
        (r,) = result["renamed"]
        self.assertEqual(r["old"], "u4")
        self.assertEqual((session.prompts[-1], session.uuids[-1]), ("u4", r["new"]))
        self.assertEqual(list(hosted.queued), ["u1", "u2", "u3", r["new"]])
        self.assertFalse(any(e.get("held") for e in hosted.queued.values()))
        # Taken already: not held at all.
        hosted.queued["u2"]["taken"] = True
        reply = await self.core.call("agent.host.hold", {"session": "s1", "uuid": "u2"})
        self.assertEqual(reply["result"], {"held": False, "renamed": [], "uuids": []})

    async def test_an_edit_keeps_the_attachments_and_refuses_an_empty_reply(self) -> None:
        await self.spawn(uuid="u1")
        (session,) = self.backend.sessions
        hosted = self.host.sessions["s1"]
        hosted.queued["u1"]["taken"] = True
        content = [{"type": "text", "text": "<attachment name=\"a\"/>"}]
        await self.core.call(
            "agent.host.prompt",
            {"session": "s1", "prompt": "look", "uuid": "u2", "content": content},
        )
        await self.core.call("agent.host.prompt", {"session": "s1", "prompt": "plain", "uuid": "u3"})
        await self.core.call("agent.host.hold", {"session": "s1", "uuid": "u2"})
        reply = await self.core.call("agent.host.release", {"session": "s1", "uuid": "u3", "text": "  "})
        self.assertEqual(reply["error"]["code"], INVALID_PARAMS)
        # Still held, as they were.
        self.assertEqual([e.get("held", False) for e in hosted.queued.values()], [False, True, True])
        reply = await self.core.call("agent.host.release", {"session": "s1", "uuid": "u2", "text": "look here"})
        self.assertNotIn("error", reply["result"])
        self.assertEqual(
            session.contents[-2],
            [{"type": "text", "text": "look here"}, {"type": "text", "text": "<attachment name=\"a\"/>"}],
        )
        # Kept as it was (no text): sent as it was.
        self.assertEqual((session.prompts[-1], session.contents[-1]), ("plain", None))

    async def test_a_held_prompt_is_withdrawn_here(self) -> None:
        session, hosted = await self.queue_three()
        await self.core.call("agent.host.hold", {"session": "s1", "uuid": "u3"})
        asked = len(session.cancelled)
        # Claude Code no longer has it: not asked again.
        session.cancels = False
        reply = await self.core.call("agent.host.cancel", {"session": "s1", "uuid": "u4"})
        self.assertEqual(reply["result"], {"cancelled": True})
        self.assertEqual(len(session.cancelled), asked)
        self.assertEqual(list(hosted.queued), ["u1", "u2", "u3"])
        self.assertNotIn("u4", hosted.sends)

    async def test_a_prompt_sent_during_a_hold_waits_for_its_end(self) -> None:
        session, hosted = await self.queue_three()
        # Claude Code had taken u2 by the time u2's cancel came: nothing is
        # held once the hold is over, so the prompt sent meanwhile goes.
        session.refuses = {"u2"}
        gate = asyncio.Event()
        cancel = session.cancel

        async def slow(uuid: str) -> bool:
            await gate.wait()
            return await cancel(uuid)

        session.cancel = slow
        hold = asyncio.create_task(self.core.call("agent.host.hold", {"session": "s1", "uuid": "u2"}))
        await asyncio.sleep(0.05)
        send = asyncio.create_task(
            self.core.call("agent.host.prompt", {"session": "s1", "prompt": "thanks", "uuid": "u5"})
        )
        await asyncio.sleep(0.05)
        gate.set()
        self.assertEqual((await hold)["result"]["held"], False)
        self.assertEqual((await send)["result"], {})
        self.assertEqual(session.prompts[-1], "thanks")
        self.assertFalse(any(e.get("held") for e in hosted.queued.values()))

    async def test_a_held_prompt_that_cannot_be_sent_again_stays_held(self) -> None:
        session, hosted = await self.queue_three()
        await self.core.call("agent.host.hold", {"session": "s1", "uuid": "u3"})
        session.closed = True
        reply = await self.core.call("agent.host.release", {"session": "s1", "uuid": "u3", "text": "x"})
        result = reply["result"]
        self.assertEqual(result["renamed"], [])
        self.assertIn("cannot send", result["error"])
        self.assertEqual(list(hosted.queued), ["u1", "u2", "u3", "u4"])
        self.assertEqual(hosted.queued["u3"]["prompt"], "u3")
        self.assertTrue(hosted.queued["u3"]["held"])

    async def test_a_queued_prompt_is_moved(self) -> None:
        session, hosted = await self.queue_three()
        # u4 up one: u3 and u4 are withdrawn, newest first, and sent again
        # as u4, u3; u2 stays where it is, untouched.
        sent = len(session.prompts)
        reply = await self.core.call("agent.host.move", {"session": "s1", "uuid": "u4", "to": 1})
        result = reply["result"]
        self.assertEqual(result["moved"], True)
        self.assertEqual(result["order"], ["u2", "u4", "u3"])
        self.assertEqual(session.cancelled, ["u4", "u3"])
        self.assertEqual([r["old"] for r in result["renamed"]], ["u4", "u3"])
        new = [r["new"] for r in result["renamed"]]
        self.assertEqual(session.prompts[sent:], ["u4", "u3"])
        self.assertEqual(session.uuids[sent:], new)
        self.assertEqual(list(hosted.queued), ["u1", "u2", *new])
        self.assertEqual(result["uuids"], [])
        # The newest to the top (past the end is the last, and the first
        # is 0): u2 goes behind it, its notes with it.
        u4 = new[0]
        reply = await self.core.call("agent.host.move", {"session": "s1", "uuid": "u2", "to": 9})
        result = reply["result"]
        self.assertEqual(result["order"], [u4, new[1], "u2"])
        self.assertEqual(session.prompts[-3:], ["u4", "u3", "and this\n\n<design-notes/>"])
        # In place: nothing is withdrawn.
        asked = len(session.cancelled)
        first = next(iter(hosted.queued.values()), None)
        last = list(hosted.queued)[-1]
        reply = await self.core.call("agent.host.move", {"session": "s1", "uuid": last, "to": 2})
        self.assertEqual((reply["result"]["moved"], reply["result"]["renamed"]), (True, []))
        self.assertEqual(len(session.cancelled), asked)
        self.assertTrue(first["taken"])
        # Taken, or unknown: not moved. A bad place is refused.
        reply = await self.core.call("agent.host.move", {"session": "s1", "uuid": "u1", "to": 0})
        self.assertEqual(reply["result"], {"moved": False, "renamed": [], "uuids": []})
        reply = await self.core.call("agent.host.move", {"session": "s1", "uuid": last, "to": -1})
        self.assertEqual(reply["error"]["code"], INVALID_PARAMS)

    async def test_a_move_past_a_prompt_taken_meanwhile_is_not_made(self) -> None:
        session, hosted = await self.queue_three()
        # Claude Code took u2 while the withdrawals were on their way.
        session.refuses = {"u2"}
        reply = await self.core.call("agent.host.move", {"session": "s1", "uuid": "u4", "to": 0})
        result = reply["result"]
        self.assertEqual(result["moved"], False)
        self.assertEqual(session.cancelled, ["u4", "u3", "u2"])
        # u3 and u4 were out of the queue: sent again, in their old order.
        self.assertEqual([r["old"] for r in result["renamed"]], ["u3", "u4"])
        self.assertEqual(session.prompts[-2:], ["u3", "u4"])
        self.assertEqual(list(hosted.queued)[:3], ["u1", "u2", result["renamed"][0]["new"]])
        self.assertFalse(any(e.get("held") for e in hosted.queued.values()))

    async def test_a_held_prompt_is_moved_without_sending(self) -> None:
        session, hosted = await self.queue_three()
        await self.core.call("agent.host.hold", {"session": "s1", "uuid": "u3"})
        sent, asked = len(session.prompts), len(session.cancelled)
        # Among the held: only reordered.
        reply = await self.core.call("agent.host.move", {"session": "s1", "uuid": "u4", "to": 1})
        self.assertEqual(reply["result"]["order"], ["u2", "u4", "u3"])
        self.assertEqual((len(session.prompts), len(session.cancelled)), (sent, asked))
        self.assertEqual(reply["result"]["uuids"], ["u4", "u3"])
        # Over the line: u2 is withdrawn and held behind them, so the held
        # ones stay the tail.
        reply = await self.core.call("agent.host.move", {"session": "s1", "uuid": "u2", "to": 2})
        self.assertEqual(reply["result"]["order"], ["u4", "u3", "u2"])
        self.assertEqual(session.cancelled[asked:], ["u2"])
        self.assertEqual(reply["result"]["uuids"], ["u4", "u3", "u2"])
        self.assertEqual(len(session.prompts), sent)
        # Released, they go in the new order.
        reply = await self.core.call("agent.host.release", {"session": "s1", "uuid": "u4"})
        self.assertEqual([r["old"] for r in reply["result"]["renamed"]], ["u4", "u3", "u2"])
        self.assertEqual(session.prompts[sent:], ["u4", "u3", "and this\n\n<design-notes/>"])

    async def test_a_move_short_of_the_held_ones_sends_them_again(self) -> None:
        session, hosted = await self.queue_three()
        await self.core.call("agent.host.hold", {"session": "s1", "uuid": "u4"})
        sent, asked = len(session.prompts), len(session.cancelled)
        reply = await self.core.call("agent.host.move", {"session": "s1", "uuid": "u3", "to": 0})
        result = reply["result"]
        self.assertEqual(result["order"], ["u3", "u2", "u4"])
        # u2 and u3 go again, ahead of u4, which stays held.
        self.assertEqual(session.cancelled[asked:], ["u3", "u2"])
        self.assertEqual(session.prompts[sent:], ["u3", "and this\n\n<design-notes/>"])
        self.assertEqual([r["old"] for r in result["renamed"]], ["u3", "u2"])
        self.assertEqual(result["uuids"], ["u4"])
        self.assertEqual(list(hosted.queued)[-1], "u4")

    async def test_a_held_message_is_delivered(self) -> None:
        await self.spawn(prompt=None)
        (session,) = self.backend.sessions
        reply = await self.core.call("agent.host.deliver", {"session": "s1", "holdId": "h1"})
        self.assertEqual(reply["result"], {"outcome": "delivered"})
        reply = await self.core.call("agent.host.deliver", {"session": "s1", "holdId": None})
        self.assertEqual(session.delivered, ["h1", None])
        reply = await self.core.call("agent.host.deliver", {"session": "nope", "holdId": "h1"})
        self.assertEqual(reply["error"]["code"], NOT_FOUND)

    async def test_a_prompt_that_cannot_be_sent_is_not_queued(self) -> None:
        await self.spawn(prompt=None)
        (session,) = self.backend.sessions
        session.closed = True
        reply = await self.core.call("agent.host.prompt", {"session": "s1", "prompt": "x", "uuid": "u1"})
        self.assertIn("error", reply)
        self.assertEqual(self.host.sessions["s1"].queued, {})

    def test_lifecycle_messages_are_followed_until_the_prompt_is_done(self) -> None:
        queued: dict = {}
        from strata_sidecar.host import queue_prompt

        for i in range(MAX_QUEUED + 2):
            queue_prompt(queued, f"u{i}", "x" * 5000, 1)
        self.assertEqual(len(queued), MAX_QUEUED)
        self.assertNotIn("u0", queued)
        self.assertEqual(len(queued["u5"]["prompt"]), 4096)
        self.assertTrue(queued["u5"]["truncated"])

        def say(uuid: str, state: str) -> None:
            track_queued(queued, {"type": "command_lifecycle", "command_uuid": uuid, "state": state})

        say("u5", "started")
        self.assertTrue(queued["u5"]["taken"])
        # An interrupt put it back.
        say("u5", "queued")
        self.assertFalse(queued["u5"]["taken"])
        say("u5", "completed")
        say("u6", "cancelled")
        say("unknown", "completed")
        track_queued(queued, {"type": "system", "subtype": "init", "command_uuid": "u7", "state": "completed"})
        self.assertEqual(len(queued), MAX_QUEUED - 2)
        self.assertNotIn("u5", queued)
        self.assertIn("u7", queued)

    async def test_the_tasks_still_running_are_reported_when_it_attaches(self) -> None:
        await self.spawn()
        (session,) = self.backend.sessions
        started = {
            "type": "system",
            "subtype": "task_started",
            "task_id": "b1",
            "description": "nix build",
            "task_type": "local_bash",
            "data": {"subagent_type": None},
        }
        session.say(started)
        session.say({**started, "task_id": "a1", "task_type": "local_agent", "data": {"subagent_type": "Explore"}})
        session.say(RESULT)
        for _ in range(3):
            await self.core.next()
        # The turn is over; the background task is not.
        await self.core.stop()
        await self.core.start()
        method, params = await self.core.next()
        self.assertEqual(method, "agent.host.attach")
        tasks = params["sessions"][0]["tasks"]
        self.assertEqual(
            [{k: v for k, v in t.items() if k != "startedAt"} for t in tasks],
            [
                {"taskId": "b1", "taskType": "local_bash", "description": "nix build"},
                {"taskId": "a1", "taskType": "local_agent", "subagentType": "Explore", "description": "nix build"},
            ],
        )
        self.assertTrue(all(isinstance(t["startedAt"], int) for t in tasks))

    def test_task_messages_are_followed_until_the_task_ends(self) -> None:
        tasks: dict = {}

        def say(subtype: str, task_id: str, **fields) -> None:
            track_task(tasks, {"type": "system", "subtype": subtype, "task_id": task_id, **fields}, 7)

        say("task_started", "a", task_type="local_bash", description="x" * 500)
        self.assertEqual(len(tasks["a"]["description"]), 160)
        say("task_progress", "b")  # its start was missed
        say("task_started", "c")
        say("task_started", "d")
        self.assertEqual(list(tasks), ["a", "b", "c", "d"])
        say("task_notification", "a", status="completed")
        say("task_updated", "b", patch={"status": "killed"})
        say("task_updated", "c", status="running")
        say("task_updated", "d", status="failed")
        self.assertEqual(list(tasks), ["c"])
        # Fields in the raw data count too; other messages do not.
        track_task(tasks, {"type": "system", "subtype": "task_notification", "data": {"task_id": "c"}}, 8)
        track_task(tasks, {"type": "assistant", "subtype": "task_started", "task_id": "z"}, 8)
        self.assertEqual(tasks, {})
        for n in range(40):
            say("task_started", f"t{n}")
        self.assertEqual(len(tasks), 32)
        self.assertNotIn("t0", tasks)

    async def reattach(self, host: Host) -> None:
        """Runs `host` instead of the one set up."""
        self.stop.set()
        await asyncio.wait_for(self.runner, 5)
        await self.core.stop()
        self.host = host
        self.stop = asyncio.Event()
        await self.core.start()
        self.runner = asyncio.create_task(run(self.host, self.path, self.stop))

    def test_the_build_is_the_store_path(self) -> None:
        self.assertEqual(
            store_path(Path("/nix/store/abc-strata-sidecar-0.1.0/lib/python3.13/site-packages/strata_sidecar/__init__.py")),
            "/nix/store/abc-strata-sidecar-0.1.0",
        )
        self.assertIsNone(store_path(Path("/home/me/src/strata/sidecar/strata_sidecar/__init__.py")))
        self.assertIsNone(store_path(Path("/nix/store")))

    # ---- Permission requests and questions ----

    async def ask(self, session, tool: str = "Bash", input=None, **context):
        """Makes the session ask; returns the task waiting on the answer."""
        context.setdefault("toolUseId", "t1")
        return asyncio.create_task(session.ask(tool, input or {"command": "ls"}, context))

    async def test_a_request_waits_for_its_answer(self) -> None:
        await self.spawn()
        (session,) = self.backend.sessions
        waiting = await self.ask(session, title="Claude wants to run ls")
        self.assertEqual(
            await self.core.next(),
            (
                "agent.host.request",
                {
                    "session": "s1",
                    "toolUseId": "t1",
                    "title": "Claude wants to run ls",
                    "tool": "Bash",
                    "input": {"command": "ls"},
                },
            ),
        )
        await asyncio.sleep(0.05)
        self.assertFalse(waiting.done())
        answer = {"session": "s1", "toolUseId": "t1", "decision": "deny", "message": "no"}
        self.assertEqual((await self.core.call("agent.host.answer", answer))["result"], {})
        self.assertEqual(
            await asyncio.wait_for(waiting, 5),
            {"decision": "deny", "message": "no", "answers": None, "planAppend": None, "interrupt": False},
        )
        # Answered once; a second answer finds nothing waiting.
        reply = await self.core.call("agent.host.answer", {**answer, "decision": "allow"})
        self.assertEqual(reply["error"]["code"], NOT_FOUND)
        self.assertEqual(self.host.sessions["s1"].requests, {})

    async def test_bad_answers_are_refused(self) -> None:
        await self.spawn()
        waiting = await self.ask(self.backend.sessions[0])
        await self.core.next()
        for bad in [{"decision": "maybe"}, {"decision": "allow", "answers": [1]}, {"decision": "deny", "message": 3}, {"decision": "allow", "planAppend": 4}]:
            reply = await self.core.call("agent.host.answer", {"session": "s1", "toolUseId": "t1", **bad})
            self.assertEqual(reply["error"]["code"], INVALID_PARAMS, bad)
        self.assertFalse(waiting.done())
        waiting.cancel()

    async def test_an_approved_plan_gets_what_strata_adds(self) -> None:
        await self.spawn()
        waiting = await self.ask(self.backend.sessions[0], tool="ExitPlanMode", input={"plan": "p"})
        await self.core.next()
        answer = {"session": "s1", "toolUseId": "t1", "decision": "allow", "planAppend": "approved"}
        self.assertEqual((await self.core.call("agent.host.answer", answer))["result"], {})
        self.assertEqual((await asyncio.wait_for(waiting, 5))["planAppend"], "approved")

    async def test_an_answer_in_the_reply_needs_no_wait(self) -> None:
        # An "always allow" rule answers at once.
        self.core.results["agent.host.request"] = {"id": None, "answer": {"decision": "allow"}}
        await self.spawn()
        waiting = await self.ask(self.backend.sessions[0])
        self.assertEqual(await asyncio.wait_for(waiting, 5), {"decision": "allow"})
        self.assertEqual(self.host.sessions["s1"].requests, {})

    async def test_a_refused_request_is_denied(self) -> None:
        self.core.errors["agent.host.request"] = {"code": INVALID_PARAMS, "message": "too many requests are waiting"}
        await self.spawn()
        waiting = await self.ask(self.backend.sessions[0])
        answer = await asyncio.wait_for(waiting, 5)
        self.assertEqual(answer["decision"], "deny")
        self.assertIn("too many requests", answer["message"])

    async def test_a_cancelled_request_is_withdrawn(self) -> None:
        await self.spawn()
        waiting = await self.ask(self.backend.sessions[0])
        await self.core.next()
        # The SDK cancels the callback when the turn is interrupted.
        waiting.cancel()
        self.assertEqual(
            await self.core.next(), ("agent.host.withdraw", {"session": "s1", "toolUseId": "t1"})
        )
        self.assertEqual(self.host.sessions["s1"].requests, {})

    async def test_requests_outlive_a_core_restart(self) -> None:
        await self.spawn()
        (session,) = self.backend.sessions
        first = await self.ask(session)
        await self.core.next()
        await self.core.stop()
        # Asked while strata-core is away: the attach carries both.
        second = await self.ask(
            session, "AskUserQuestion", {"questions": [{"question": "Which?"}]}, toolUseId="t2"
        )
        await asyncio.sleep(0.1)
        await self.core.start()
        method, params = await self.core.next()
        self.assertEqual(method, "agent.host.attach")
        (s1,) = params["sessions"]
        self.assertEqual([r["toolUseId"] for r in s1["requests"]], ["t1", "t2"])
        self.assertEqual(s1["requests"][1]["input"], {"questions": [{"question": "Which?"}]})
        reply = await self.core.call(
            "agent.host.answer",
            {"session": "s1", "toolUseId": "t2", "decision": "allow", "answers": ["this"]},
        )
        self.assertEqual(reply["result"], {})
        self.assertEqual((await asyncio.wait_for(second, 5))["answers"], ["this"])
        self.assertFalse(first.done())
        first.cancel()

    async def test_titles_come_from_the_backend(self) -> None:
        params = {"session": "s1", "cwd": "/src/x"}
        reply = await self.core.call("agent.host.title", params)
        self.assertEqual(reply["result"], {"title": None})
        self.backend.the_title = "Fix the flaky test"
        reply = await self.core.call("agent.host.title", params)
        self.assertEqual(reply["result"], {"title": "Fix the flaky test"})
        reply = await self.core.call("agent.host.title", {"session": "s1"})
        self.assertEqual(reply["error"]["code"], INVALID_PARAMS)

    async def test_pull_request_text_comes_from_the_backend(self) -> None:
        params = {"session": "s1", "cwd": "/src/x", "brief": "b", "issue": 4, "commits": ["c"], "extra": 1}
        reply = await self.core.call("agent.host.pullRequestText", params)
        # None written: an error, and strata-core uses the title and brief.
        self.assertEqual(reply["error"]["code"], INTERNAL_ERROR)
        self.backend.the_pull_request = ("Move the footer", "Body")
        reply = await self.core.call("agent.host.pullRequestText", params)
        self.assertEqual(reply["result"], {"title": "Move the footer", "body": "Body"})
        self.assertEqual(self.backend.pr_facts["issue"], 4)
        self.assertNotIn("extra", self.backend.pr_facts)
        reply = await self.core.call("agent.host.pullRequestText", {"session": "s1"})
        self.assertEqual(reply["error"]["code"], INVALID_PARAMS)

    async def test_a_rename_reaches_the_session_or_its_transcript(self) -> None:
        rename = {"session": "s1", "cwd": "/src/x", "title": "Lock footer"}
        await self.spawn()
        (session,) = self.backend.sessions
        # No turn has ended: nothing to record it in yet.
        reply = await self.core.call("agent.host.rename", rename)
        self.assertEqual(reply["result"], {"renamed": None})
        self.assertEqual((session.renames, self.backend.stored), ([], {}))

        session.say(RESULT)
        await self.core.next()
        reply = await self.core.call("agent.host.rename", rename)
        self.assertEqual(reply["result"], {"renamed": "session"})
        self.assertEqual(session.renames, ["Lock footer"])

        # A Claude Code that refuses: the transcript carries it.
        session.takes_renames = False
        reply = await self.core.call("agent.host.rename", rename)
        self.assertEqual(reply["result"], {"renamed": "transcript"})
        self.assertEqual(self.backend.stored, {"s1": "Lock footer"})

        # Not running: the transcript, or nothing if there is none.
        await self.core.call("agent.host.stop", {"session": "s1"})
        reply = await self.core.call("agent.host.rename", {**rename, "title": "Ship it"})
        self.assertEqual(reply["result"], {"renamed": "transcript"})
        self.assertEqual(self.backend.stored, {"s1": "Ship it"})
        self.backend.stored = None
        reply = await self.core.call("agent.host.rename", rename)
        self.assertEqual(reply["result"], {"renamed": None})

    # ---- Model and permission mode ----

    async def test_a_session_starts_with_its_model_and_mode(self) -> None:
        await self.spawn(model="sonnet", permissionMode="plan")
        (session,) = self.backend.sessions
        self.assertEqual((session.model, session.mode), ("sonnet", "plan"))
        # Without them, Claude Code's settings decide.
        await self.spawn("s2")
        self.assertEqual((self.backend.sessions[1].model, self.backend.sessions[1].mode), (None, None))
        reply = await self.spawn("s3", permissionMode="yolo")
        self.assertEqual(reply["error"]["code"], INVALID_PARAMS)

    async def test_a_session_in_plan_mode_is_told_where_it_leads(self) -> None:
        await self.spawn(permissionMode="plan", planExitMode="auto")
        (session,) = self.backend.sessions
        self.assertEqual((session.mode, session.plan_exit), ("plan", "auto"))
        await self.spawn("s2", permissionMode="plan")
        self.assertIsNone(self.backend.sessions[1].plan_exit)
        # Never into bypass, nor an unknown mode: nothing starts.
        for bad in ["bypassPermissions", "yolo"]:
            reply = await self.spawn(f"s-{bad}", permissionMode="plan", planExitMode=bad)
            self.assertEqual(reply["error"]["code"], INVALID_PARAMS, bad)
        self.assertEqual(len(self.backend.sessions), 2)

    async def test_the_model_and_mode_change_while_it_runs(self) -> None:
        await self.spawn()
        (session,) = self.backend.sessions
        reply = await self.core.call("agent.host.model", {"session": "s1", "model": "opus[1m]"})
        self.assertEqual(reply["result"], {})
        await self.core.call("agent.host.model", {"session": "s1", "model": "default"})
        await self.core.call("agent.host.model", {"session": "s1", "model": None})
        self.assertEqual(session.models, ["opus[1m]", None, None])
        reply = await self.core.call("agent.host.mode", {"session": "s1", "mode": "acceptEdits"})
        self.assertEqual(reply["result"], {"applied": True})
        self.assertEqual(session.modes, ["acceptEdits"])

        # Bypass needs a session started in it: nothing changes.
        reply = await self.core.call("agent.host.mode", {"session": "s1", "mode": "bypassPermissions"})
        self.assertEqual(reply["result"], {"applied": False})
        self.assertEqual(session.modes, ["acceptEdits"])

        for bad in [{"mode": "yolo"}, {"mode": None}, {}]:
            reply = await self.core.call("agent.host.mode", {"session": "s1", **bad})
            self.assertEqual(reply["error"]["code"], INVALID_PARAMS, bad)
        reply = await self.core.call("agent.host.model", {"session": "s1", "model": ""})
        self.assertEqual(reply["error"]["code"], INVALID_PARAMS)
        # A session that is not open: strata-core keeps them for its start.
        reply = await self.core.call("agent.host.mode", {"session": "nope", "mode": "plan"})
        self.assertEqual(reply["error"]["code"], NOT_FOUND)
        reply = await self.core.call("agent.host.model", {"session": "nope", "model": "haiku"})
        self.assertEqual(reply["error"]["code"], NOT_FOUND)

    async def test_a_session_started_in_bypass_takes_it_again(self) -> None:
        await self.spawn(permissionMode="bypassPermissions")
        (session,) = self.backend.sessions
        await self.core.call("agent.host.mode", {"session": "s1", "mode": "default"})
        reply = await self.core.call("agent.host.mode", {"session": "s1", "mode": "bypassPermissions"})
        self.assertEqual(reply["result"], {"applied": True})
        self.assertEqual(session.modes, ["default", "bypassPermissions"])

    async def test_a_resumed_session_takes_renames_at_once(self) -> None:
        await self.spawn(resume=True)
        reply = await self.core.call(
            "agent.host.rename", {"session": "s1", "cwd": "/src/x", "title": "Lock footer"}
        )
        self.assertEqual(reply["result"], {"renamed": "session"})

    async def test_the_design_tool_calls_strata_core_for_its_session(self) -> None:
        await self.spawn(session="s2")
        (session,) = self.backend.sessions
        design = {"path": ".strata/design/a.html", "rev": 1, "notes": []}
        self.core.results["agent.host.design"] = design
        self.assertEqual(await session.design_tool("open", ".strata/design/a.html"), design)
        self.assertEqual(
            await self.core.next(),
            ("agent.host.design", {"session": "s2", "action": "open", "path": ".strata/design/a.html"}),
        )
        self.core.results["agent.host.design"] = None
        self.assertIsNone(await session.design_tool("close", None))
        self.assertEqual(await self.core.next(), ("agent.host.design", {"session": "s2", "action": "close"}))
        # A path strata-core refuses comes back as its error.
        self.core.errors_once["agent.host.design"] = {"code": INVALID_PARAMS, "message": "not inside the worktree"}
        with self.assertRaises(RpcError) as refused:
            await session.design_tool("open", "/etc/passwd.html")
        self.assertEqual((refused.exception.code, refused.exception.message), (INVALID_PARAMS, "not inside the worktree"))
        await self.core.next()
        # While strata-core is away it cannot wait for the next attach.
        self.host.detach()
        with self.assertRaises(RuntimeError):
            await session.design_tool("open", ".strata/design/a.html")

    async def test_the_proposal_tools_call_strata_core_for_their_session(self) -> None:
        await self.spawn(session="s2")
        (session,) = self.backend.sessions
        proposal = {"title": "Sounds", "branch": "sounds", "brief": "Goal: x"}
        self.core.results["agent.host.session"] = {**proposal, "proposedAt": 1}
        self.assertEqual(await session.session_tool("propose_session", proposal), {**proposal, "proposedAt": 1})
        self.assertEqual(
            await self.core.next(),
            ("agent.host.session", {**proposal, "session": "s2", "action": "propose_session"}),
        )
        # The session is the host's to say, not the arguments'.
        await session.session_tool("get_brief", {"agent": "x", "session": "s9"})
        self.assertEqual(
            await self.core.next(),
            ("agent.host.session", {"agent": "x", "session": "s2", "action": "get_brief"}),
        )
        self.core.errors_once["agent.host.session"] = {"code": INVALID_PARAMS, "message": "not in a project"}
        with self.assertRaises(RpcError):
            await session.session_tool("propose_session", proposal)
        await self.core.next()
        self.host.detach()
        with self.assertRaises(RuntimeError):
            await session.session_tool("get_snapshot", {})

    async def test_an_intake_session_gets_its_snapshot_and_no_design_tool(self) -> None:
        reply = await self.spawn(intake={"snapshot": "<strata-snapshot>...</strata-snapshot>"}, model="sonnet")
        self.assertEqual(reply["result"], {})
        (session,) = self.backend.sessions
        self.assertEqual(session.intake_snapshot, "<strata-snapshot>...</strata-snapshot>")
        self.assertIsNone(session.design_tool)
        self.assertEqual(session.model, "sonnet")
        # Its tools call strata-core for its session.
        proposal = {"title": "Drawer", "branch": "drawer", "brief": "Goal: x"}
        self.core.results["agent.host.intake"] = {**proposal, "model": None}
        self.assertEqual(await session.intake_tool("propose_session", proposal), {**proposal, "model": None})
        self.assertEqual(
            await self.core.next(),
            ("agent.host.intake", {**proposal, "session": "s1", "action": "propose_session"}),
        )
        # The session is the host's to say, not the arguments'.
        await session.intake_tool("get_brief", {"agent": "drawer", "session": "s9"})
        self.assertEqual(
            await self.core.next(),
            ("agent.host.intake", {"agent": "drawer", "session": "s1", "action": "get_brief"}),
        )
        self.core.errors_once["agent.host.intake"] = {"code": INVALID_PARAMS, "message": "taken"}
        with self.assertRaises(RpcError):
            await session.intake_tool("propose_session", proposal)
        await self.core.next()
        # A GitHub read does not wait behind the reports: it orders nothing
        # and takes seconds.
        github = {"repo": "o/r", "text": "<strata-github repo=\"o/r\" number=12>...</strata-github>"}
        self.core.results["agent.host.intake"] = github
        async with self.host._report_lock:
            answer = await asyncio.wait_for(session.intake_tool("github_get", {"number": 12}), 5)
        self.assertEqual(answer, github)
        self.assertEqual(
            await self.core.next(),
            ("agent.host.intake", {"number": 12, "session": "s1", "action": "github_get"}),
        )
        # Nor the hook's message, which waits for the user's Send.
        self.core.results["agent.host.intake"] = {"decision": "deny", "reason": "declined"}
        async with self.host._report_lock:
            answer = await asyncio.wait_for(
                session.intake_tool("send_message", {"to": "Drawer", "message": "Hi", "tool_use_id": "t1"}), 5
            )
        self.assertEqual(answer["decision"], "deny")
        await self.core.next()
        # Nor the proposal tools.
        self.assertIsNone(session.session_tool)
        # Any other session has its design and proposal tools, and no
        # snapshot or intake tools.
        await self.spawn(session="s2")
        self.assertIsNone(self.backend.sessions[1].intake_snapshot)
        self.assertIsNone(self.backend.sessions[1].intake_tool)
        self.assertIsNotNone(self.backend.sessions[1].design_tool)
        self.assertIsNotNone(self.backend.sessions[1].session_tool)
        for bad in ({"snapshot": 3}, "text", {}):
            reply = await self.spawn(session="s3", intake=bad)
            self.assertEqual(reply["error"]["code"], INVALID_PARAMS, bad)
        self.assertEqual(len(self.backend.sessions), 2)


if __name__ == "__main__":
    unittest.main()
