import asyncio
import json
import os
import sys
import tempfile
import unittest
from dataclasses import replace
from pathlib import Path
from unittest.mock import patch

from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client

from righty.config import registry
from righty.runs import SquadRuns, save
from righty.server import handoff


class ParallelTests(unittest.IsolatedAsyncioTestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.config = self.root / "bots.toml"
        self.config.write_text("""
[bots.alpha]
name = "Alpha"
provider = "codex"
instructions = "A only"
sandbox = "read-only"
[bots.beta]
name = "Beta"
provider = "codex"
instructions = "B only"
sandbox = "read-only"
[squads.desk]
name = "Desk"
members = ["alpha", "beta"]
""")
        self.bots, squads = registry(self.config)
        self.squad = squads["desk"]
        self.store = SquadRuns(self.config, "desk", self.root)
        self.id = self.store.start(self.root, "request", "material", self.squad)["run_id"]
        self.jobs = [dict(member="alpha", task="count", context="one"),
                     dict(member="beta", task="check", context="two")]

    async def batch(self, revision=0, jobs=None):
        return await self.store.assign_parallel(self.id, self.root, self.squad, self.bots,
                                                self.jobs if jobs is None else jobs, revision, handoff)

    async def single(self, revision, member="alpha", task="count"):
        return await self.store.assign(self.id, self.root, self.squad, self.bots,
                                       member, task, "retry", revision, handoff)

    def state(self):
        return self.store.status(self.id, self.root, 3, True)

    async def test_overlap_in_order_checkpoints_and_replay(self):
        both_started = asyncio.Barrier(2)
        release = asyncio.Event()

        async def work(member, bot, root, task, brief, *, worker_id):
            self.assertEqual(json.loads(brief)["handoff"], "one" if member == "alpha" else "two")
            await both_started.wait()
            if member == "alpha":
                await release.wait()
            return dict(status="completed", run_id=str(worker_id), text=member)

        with patch("righty.runs.run", side_effect=work) as worker:
            running = asyncio.create_task(self.batch())
            async with asyncio.timeout(2):
                while self.state()["completed_handoffs"] != 1:
                    await asyncio.sleep(.01)
            self.assertEqual(self.state()["attempts"][1]["text"], "beta")
            ids = [a["worker_run_id"] for a in self.state()["batch"]]
            self.assertEqual(len(set(ids)), 2)
            self.assertEqual((await self.batch())["status"], "running")
            with self.assertRaises(ValueError):
                await self.single(2)
            release.set()
            result = await running
            self.assertEqual([r["text"] for r in result["results"]], ["alpha", "beta"])
            self.assertEqual([r["worker_run_id"] for r in result["results"]], ids)
            self.assertEqual((result["revision"], result["remaining_handoffs"]), (2, 1))
            self.assertEqual(await self.batch(), result)
            with self.assertRaises(ValueError):
                await self.batch(2)
            self.assertEqual(worker.await_count, 2)
        with patch("righty.runs.run", return_value=dict(status="completed", run_id="c", text="ok")):
            self.assertEqual((await self.single(2))["remaining_handoffs"], 0)

    async def test_atomic_validation_pending_cancel_and_recovery(self):
        self.bots["alpha"] = replace(self.bots["alpha"], sandbox=None)
        a, b = self.jobs
        for jobs in ([], [a], [a, a], [a, dict(b, task=" ")], [a, dict(b, member="missing")]):
            with self.assertRaises(ValueError):
                await self.batch(jobs=jobs)
            self.assertEqual(self.state()["revision"], 0)
        pending = await self.batch()
        self.assertEqual(pending["argv"][-2:], ["run-parallel", "desk"])
        self.store = SquadRuns(self.config, "desk", self.root)
        self.assertEqual(pending, await self.batch())
        with self.assertRaises(ValueError):
            await self.batch(jobs=[a, dict(b, context="changed")])
        with self.assertRaises(ValueError):
            await self.store.execute_host(pending["stdin"], "beta", self.root, self.squad, self.bots["beta"])
        cancelled = self.store.cancel_pending(self.id, self.root, 3, 2, "cancel")
        self.assertEqual((cancelled["failed_attempts"], cancelled["remaining_handoffs"]), (2, 3))
        with self.assertRaises(ValueError):
            await self.store.execute_parallel_host(pending["stdin"], self.root, self.squad, self.bots)

    async def test_retry_only_failed_member_and_fallback(self):
        with patch("righty.runs.run", side_effect=[
            dict(status="error", run_id="f1", error="failed"),
            dict(status="completed", run_id="ok", text="keep"),
            dict(status="error", run_id="f2", error="failed")
        ]) as worker:
            result = await self.batch()
            self.assertEqual((result["status"], result["remaining_handoffs"]), ("blocked", 2))
            self.assertFalse(result["failed_assignments"][0]["fallback_allowed"])
            with self.assertRaises(ValueError):
                self.store.finish(self.id, self.root, 3, 2, "too soon")
            with self.assertRaises(ValueError):
                self.store.transition(self.id, self.root, self.squad, 2, "submit",
                                      title="too soon", files=["bots.toml"])
            with self.assertRaises(ValueError):
                await self.single(2, "beta", "check")
            retry = await self.single(2)
            self.assertTrue(retry["fallback_allowed"])
            with self.assertRaises(ValueError):
                self.store.record_fallback(self.id, self.root, 3, 3, "beta", "wrong")
            done = self.store.record_fallback(self.id, self.root, 3, 3, "alpha", "substitute")
            self.assertEqual((done["status"], done["remaining_handoffs"]), ("ready", 2))
            self.assertEqual([c.args[0] for c in worker.await_args_list], ["alpha", "beta", "alpha"])
            self.assertEqual(self.state()["attempts"][1]["text"], "keep")

    async def test_two_failed_members_recover_independently(self):
        with patch("righty.runs.run", side_effect=[
            dict(status="error", run_id=str(i), error="timeout") for i in range(4)
        ]):
            await self.batch()
            again = await self.batch(2)
        self.assertEqual([f["consecutive_failures"] for f in again["failed_assignments"]], [2, 2])
        partial = self.store.record_fallback(self.id, self.root, 3, 4, "beta", "B")
        self.assertEqual(partial["status"], "blocked")
        self.assertEqual(partial["failed_assignment"]["member"], "alpha")
        done = self.store.record_fallback(self.id, self.root, 3, 5, "alpha", "A")
        self.assertEqual((done["status"], done["leader_fallbacks"]), ("ready", 2))

    async def test_interruption_preserves_saved_work(self):
        async def work(member, *args, **kwargs):
            if member == "alpha":
                await asyncio.Future()
            return dict(status="completed", run_id="done", text="keep")
        with patch("righty.runs.run", side_effect=work):
            task = asyncio.create_task(self.batch())
            async with asyncio.timeout(2):
                while self.state()["completed_handoffs"] != 1:
                    await asyncio.sleep(.01)
            checkpoint = self.state()["attempts"]
            task.cancel()
            with self.assertRaises(asyncio.CancelledError):
                await task
        self.assertEqual([a["status"] for a in self.state()["attempts"]], ["interrupted", "completed"])
        # Simulate losing the owning process immediately after the first saved result.
        path = self.store.path(self.id)
        save(path, dict(self.store.read(path), attempts=checkpoint, status="running"))
        recovered = self.state()
        self.assertEqual(recovered["failed_assignments"][0]["member"], "alpha")
        self.assertFalse(recovered["fallback_allowed"])
        with patch("righty.runs.run", return_value=dict(status="completed", run_id="ok", text="A")):
            await self.single(2)
        self.assertEqual(self.state()["status"], "ready")
        self.assertEqual(self.state()["attempts"][1]["text"], "keep")

    async def test_mcp_host_command_runs_two_real_cli_processes_together(self):
        self.config.write_text(self.config.read_text().replace('sandbox = "read-only"', '', 1))
        binary = self.root / "codex"
        binary.write_text("#!" + sys.executable + """
import pathlib, sys, time
prompt = sys.stdin.read()
mine, other = ("alpha", "beta") if "A only" in prompt else ("beta", "alpha")
assert ("--sandbox" in sys.argv) == (mine == "beta")
pathlib.Path(mine).touch()
deadline = time.monotonic() + 4
while not pathlib.Path(other).exists():
    assert time.monotonic() < deadline, "second process did not start concurrently"
    time.sleep(.02)
pathlib.Path(sys.argv[sys.argv.index("-o")+1]).write_text(mine)
print('{"type":"turn.completed"}')
""")
        binary.chmod(0o700)
        env = dict(PATH=str(self.root), XDG_STATE_HOME=str(self.root))
        params = StdioServerParameters(command=sys.executable, cwd=str(self.root), env=env,
            args=["-I", "-m", "righty.cli", "--config", str(self.config), "serve", "desk"])
        async with stdio_client(params) as (r, w), ClientSession(r, w) as client:
            await client.initialize()
            start = (await client.call_tool("run_desk", dict(cwd=str(self.root), task="test"))).structuredContent
            ref = dict(run_id=start["run_id"], revision=0, assignments=self.jobs)
            pending = (await client.call_tool(start["parallel_tool"], ref)).structuredContent
            self.assertEqual(pending["status"], "requires_host_execution")
            async def invoke():
                process = await asyncio.create_subprocess_exec(*pending["argv"], cwd=pending["cwd"],
                    env={**os.environ, **env}, stdin=asyncio.subprocess.PIPE, stdout=asyncio.subprocess.PIPE,
                    stderr=asyncio.subprocess.PIPE)
                out, err = await process.communicate(json.dumps(pending["stdin"]).encode())
                return process.returncode, out, err
            code, out, err = await invoke()
            self.assertEqual(code, 0, (out, err))
            self.assertEqual([a["text"] for a in json.loads(out)["results"]], ["alpha", "beta"])
            self.assertNotEqual((await invoke())[0], 0)
            replay = (await client.call_tool(start["parallel_tool"], ref)).structuredContent
            self.assertEqual(replay["completed_handoffs"], 2)
