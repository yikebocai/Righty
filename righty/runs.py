"""Checkpoints for individual assignments and parallel batches chosen by Codex."""
import asyncio
import fcntl
import json
import os
import tempfile
import uuid
from contextlib import contextmanager
from datetime import datetime, timezone
from pathlib import Path

from . import delivery
from .runner import run
from .squad import MEMBER_INSTRUCTIONS, squad_member


def save(path, state):
    with tempfile.NamedTemporaryFile(mode="w", dir=path.parent, delete=False) as f:
        tmp = Path(f.name)
        try:
            json.dump(state, f, ensure_ascii=False)
            f.flush()
            os.fsync(f.fileno())
        except BaseException:
            tmp.unlink(missing_ok=True)
            raise
    tmp.replace(path)


def failure_count(attempts):
    """Count adjacent errors with distinct worker IDs for the same assignment."""
    last = attempts[-1]
    ids = set()
    for attempt in reversed(attempts):
        worker_id = attempt.get("worker_run_id")
        if (attempt["status"] != "error" or not worker_id or worker_id in ids
                or attempt.get("bot") != last.get("bot") or attempt.get("task") != last.get("task")):
            break
        ids.add(worker_id)
    return len(ids)


def unresolved(state):
    """Only retries of the outstanding members can extend an unfinished batch."""
    if "parallel_start" not in state:
        return {}
    groups = {}
    for attempt in state["attempts"][state["parallel_start"]:]:
        groups.setdefault(attempt["bot"], []).append(attempt)
    failures = {}
    for member, history in groups.items():
        last = history[-1]
        if last["status"] in ("completed", "leader_fallback"):
            continue
        count = failure_count(history)
        failures[member] = dict(member=member, task=last["task"], status=last["status"],
                                error=last.get("error"), consecutive_failures=count,
                                fallback_allowed=count >= 2)
    return failures


def recovery(state):
    attempts = state["attempts"]
    result = dict(consecutive_failures=0, fallback_allowed=False)
    if state["status"] != "blocked" or not attempts:
        return result
    if "parallel_start" in state:
        failures = list(unresolved(state).values())
        result["failed_assignments"] = failures
        if not failures:
            return result
        selected = max(failures, key=lambda f: f["consecutive_failures"])
        member, task, count = selected["member"], selected["task"], selected["consecutive_failures"]
    else:
        member, task = attempts[-1].get("bot"), attempts[-1].get("task")
        count = failure_count(attempts)
    if count and member and task:
        result.update(failed_assignment={"member": member, "task": task},
                      consecutive_failures=count, fallback_allowed=count >= 2)
    return result


def settle(state):
    """Publish a terminal state only after every worker has saved its result."""
    if "parallel_start" in state:
        failures = unresolved(state)
        if failures:
            state.update(status="blocked", error="Unresolved assignments: " + ", ".join(failures))
            return
        del state["parallel_start"]
    elif state["attempts"][-1]["status"] not in ("completed", "leader_fallback"):
        state["status"] = "blocked"
        return
    state.pop("error", None)
    state["status"] = "revising" if state.get("feedback") else "ready"


def last_group(state):
    attempts = state["attempts"]
    return attempts[-attempts[-1].get("batch_size", 1):]


def finalize_group(state):
    """Keep saved results on cancellation or after the owning process exits."""
    for attempt in last_group(state):
        if attempt["status"] == "running":
            attempt.update(status="interrupted", error="Worker was interrupted")
    settle(state)


def revision_of(state):
    return len(state["attempts"]) + state.get("delivery_changes", 0)


def snapshot(state, limit, details=False):
    attempts = state["attempts"]
    used = sum(a["status"] == "completed" for a in attempts)
    round_used = sum(a["status"] == "completed" for a in attempts[state.get("round_start", 0):])
    result = dict(run_id=state["run_id"], revision=revision_of(state), status=state["status"],
                  completed_handoffs=used, remaining_handoffs=max(0, limit - round_used),
                  failed_attempts=sum(a["status"] in ("error", "interrupted") for a in attempts),
                  leader_fallbacks=sum(a["status"] == "leader_fallback" for a in attempts),
                  **recovery(state))
    if attempts and "batch_size" in attempts[-1]:
        result["batch"] = [dict(member=a["bot"], status=a["status"], worker_run_id=a.get("worker_run_id"))
                           for a in last_group(state)]
    if state.get("versions"):
        result["latest"] = state["versions"][-1]
        if details:
            result["versions"] = state["versions"]
        if state.get("feedback"):
            result["feedback"] = state["feedback"]
    if result["status"] == "blocked" and state.get("error") == "Handoff budget exhausted" and round_used < limit:
        result["status"] = "ready"
    if result["status"] == "blocked":
        result["error"] = state.get("error") or (attempts[-1].get("error") if attempts else None)
    if details:
        result.update(task=state["task"], context=state["context"], attempts=attempts)
        # Legacy article checkpoints kept deliverables separately by stage.
        for field in ("outputs", "superseded", "preview_url"):
            if field in state:
                result[field] = state[field]
        if "stage" in state:
            result["legacy_stage"] = state["stage"]
    if "result" in state:
        result["result"] = state["result"]
    return result


def require_revision(state, revision):
    current = revision_of(state)
    if type(revision) is not int or revision != current:
        raise ValueError(f"Invalid squad revision {revision}, expected {current}. Check the run status.")


def pending_reply(state, remaining):
    attempt = state["attempts"][-1]
    members = (dict(members=[a["bot"] for a in last_group(state)])
               if "batch_size" in attempt else dict(bot=attempt["bot"]))
    return dict(attempt["handoff"], **members, squad_run_id=state["run_id"],
                revision=revision_of(state), remaining_handoffs=remaining)


class SquadRuns:
    def __init__(self, config, key, directory=None):
        self.config = config
        self.key = key
        home = Path(os.environ.get("XDG_STATE_HOME", Path.home() / ".local/state"))
        self.directory = directory or home / "righty"

    def start(self, project, task, context, squad):
        if not task.strip():
            raise ValueError("Squad task must contain text")
        run_id = str(uuid.uuid4())
        folder = self.directory / "runs" / run_id
        folder.mkdir(mode=0o700, parents=True)
        state = dict(run_id=run_id, project=str(project), squad=self.key, config=str(self.config),
                     members=squad.members, status="host_leads", task=task, context=context, attempts=[])
        if squad.channels or squad.draft_only:
            state["review_required"] = True
        save(folder / "state.json", state)
        return snapshot(state, squad.max_handoffs)

    def path(self, run_id):
        if str(uuid.UUID(run_id)) != run_id:
            raise ValueError("Invalid run ID")
        for subdir in ("runs", "articles"):
            path = self.directory / subdir / run_id / "state.json"
            if path.is_file():
                return path
        raise ValueError("Unknown squad run")

    def read(self, path):
        state = json.loads(path.read_text())
        if (state["squad"], state["config"]) != (self.key, str(self.config)):
            raise ValueError("Run belongs to another squad or configuration")
        return state

    def project(self, run_id):
        return self.read(self.path(run_id))["project"]

    def checked(self, path, project):
        state = self.read(path)
        if state["project"] != str(project):
            raise ValueError("Run belongs to another project")
        return state

    @contextmanager
    def locked(self, run_id, project, squad=None):
        path = self.path(run_id)
        with (path.parent / "lock").open("a") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            state = self.checked(path, project)
            if squad and delivery.revoke_draft_publications(state, squad):
                state["delivery_changes"] = state.get("delivery_changes", 0) + 1
                save(path, state)
            if state["status"] == "running":
                finalize_group(state)
                save(path, state)
            yield path, state

    def status(self, run_id, project, limit, details=False, squad=None):
        try:
            with self.locked(run_id, project, squad) as (_, state):
                return snapshot(state, limit, details)
        except BlockingIOError:
            return snapshot(self.checked(self.path(run_id), project), limit, details)

    def recent(self, project, query=""):
        matches = []
        paths = (self.directory / "runs").glob("*/state.json")
        for path in sorted(paths, key=lambda p: p.stat().st_mtime, reverse=True):
            try:
                state = self.checked(path, project)
            except ValueError:
                continue
            version = state.get("versions", [{}])[-1]
            title = version.get("title") or state["task"][:140]
            if query.casefold() in title.casefold():
                matches.append(dict(run_id=state["run_id"], title=title, status=state["status"],
                                    version=version.get("version"), revision=revision_of(state)))
            if len(matches) >= 20:
                break
        return matches

    def transition(self, run_id, project, squad, revision, action, **params):
        if os.environ.get("RIGHTY_CHILD"):
            raise ValueError("Only the host may manage review or publication")
        with self.locked(run_id, project, squad) as (path, state):
            require_revision(state, revision)
            if state["status"] in ("completed", "awaiting_host"):
                raise ValueError("Run closed or awaiting host execution")
            if action == "draft":
                channel = params["channel"]
                if channel not in squad.draft_only:
                    raise ValueError("Choose a configured draft-only destination")
                item = delivery.current(state, params["version"])
                delivery.verify_files(state, path.parent, item)
                delivery.verify_required_files(state, item, squad, [channel])
                return dict(action="save_draft_only", channel=channel, version=item["version"],
                            files=item["files"], revision=revision, publish_allowed=False)
            if action == "submit":
                delivery.submit(state, path.parent, **params)
            elif action == "revise":
                delivery.revise(state, **params)
            elif action == "approve":
                delivery.approve(state, path.parent, squad, **params)
            elif action == "reserve":
                reservation = delivery.reserve(state, path.parent, squad, **params)
            elif action == "complete":
                delivery.complete(state, squad, **params)
            else:
                raise ValueError("Unknown delivery action")
            state["delivery_changes"] = state.get("delivery_changes", 0) + 1
            save(path, state)
            result = snapshot(state, squad.max_handoffs)
            if action == "reserve":
                result["reservation"] = reservation
            return result

    async def assign(self, run_id, project, squad, bots, member, task, context, revision, handoff):
        jobs = [dict(member=member, task=task, context=context)]
        return await self._dispatch(run_id, project, squad, bots, jobs, revision, handoff)

    async def assign_parallel(self, run_id, project, squad, bots, assignments, revision, handoff):
        if len(assignments) < 2 or len({a["member"] for a in assignments}) != len(assignments):
            raise ValueError("Choose at least two distinct members for parallel assignments")
        jobs = [dict(member=a["member"], task=a["task"], context=a.get("context", "")) for a in assignments]
        return await self._dispatch(run_id, project, squad, bots, jobs, revision, handoff)

    async def _dispatch(self, run_id, project, squad, bots, jobs, revision, handoff):
        if type(revision) is not int or revision < 0:
            raise ValueError("Pass the nonnegative revision from the squad run")
        try:
            with self.locked(run_id, project) as (path, state):
                current = snapshot(state, squad.max_handoffs)
                if revision < current["revision"]:
                    return self._replay(state, current, jobs, revision)
                require_revision(state, revision)
                if state.get("versions") and not state.get("feedback"):
                    raise ValueError("Open a revision with user feedback before assigning work")
                if state["status"] in ("completed", "awaiting_host") or len(jobs) > current["remaining_handoffs"]:
                    raise ValueError("Run closed, awaiting host execution, or insufficient handoffs")
                failures = unresolved(state)
                group = []
                for job in jobs:
                    member = job["member"]
                    if (member not in squad.members or member not in state.get("members", squad.members)
                            or not job["task"].strip()):
                        raise ValueError("Choose a roster member and supply a concrete assignment")
                    if failures and failures.get(member, {}).get("task") != job["task"]:
                        raise ValueError("Retry only unresolved members with their original task")
                    attempt = dict(bot=member, task=job["task"], context=job["context"],
                                   started_at=datetime.now(timezone.utc).isoformat())
                    if len(jobs) > 1:
                        attempt["batch_size"] = len(jobs)
                    group.append(attempt)
                state["attempts"].extend(group)
                state.pop("error", None)
                if any(bots[a["bot"]].sandbox != "read-only" for a in group):
                    ref = dict(squad=self.key, run_id=run_id, revision=revision_of(state))
                    if len(group) == 1:
                        attempt = group[0]
                        reply = handoff(self.config, "run-write", attempt["bot"], project, attempt["task"],
                                        self._brief(state, attempt))
                        reply["stdin"]["assignment"] = ref
                    else:
                        # One host command owns the batch. Never accept jobs from host stdin.
                        reply = handoff(self.config, "run-parallel", self.key, project, "", "")
                        reply["stdin"] = ref
                    for attempt in group:
                        attempt["status"] = "awaiting_host"
                    group[-1]["handoff"] = reply
                    state["status"] = "awaiting_host"
                    save(path, state)
                    return pending_reply(state, current["remaining_handoffs"])
                return await self._execute_group(path, state, project, squad, bots)
        except BlockingIOError:
            state = self.checked(self.path(run_id), project)
            current = snapshot(state, squad.max_handoffs)
            if revision < current["revision"]:
                return self._replay(state, current, jobs, revision)
            raise ValueError("An assignment is already running") from None

    @staticmethod
    def _replay(state, current, jobs, revision):
        if not state["attempts"]:
            return current
        group = last_group(state)
        if revision != current["revision"] - len(group):
            return current
        if state["status"] == "awaiting_host" or len(group) > 1:
            saved = [dict(member=a["bot"], task=a["task"], context=a.get("context", "")) for a in group]
            if jobs != saved:
                raise ValueError("Request differs from the saved assignment. Check the run status.")
            if state["status"] == "awaiting_host":
                return pending_reply(state, current["remaining_handoffs"])
            current["results"] = group
        return current

    @staticmethod
    def _brief(state, attempt):
        inputs = dict(original_task=state["task"], original_context=state["context"], handoff=attempt["context"])
        if state.get("feedback"):
            inputs.update(feedback=state["feedback"], previous_files=state["versions"][-1]["files"])
        return json.dumps(inputs, ensure_ascii=False)

    async def _execute_group(self, path, state, project, squad, bots):
        group = last_group(state)
        if len(group) > 1:
            state.setdefault("parallel_start", len(state["attempts"]) - len(group))
        for attempt in group:
            attempt["status"] = "running"
            if len(group) > 1:
                attempt["worker_run_id"] = str(uuid.uuid4())
        state["status"] = "running"
        save(path, state)

        async def worker(attempt):
            member = attempt["bot"]
            options = {"worker_id": uuid.UUID(attempt["worker_run_id"])} if len(group) > 1 else {}
            try:
                reply = await run(member, squad_member(squad, member, bots[member]), project,
                                  MEMBER_INSTRUCTIONS + "\n\n" + attempt["task"], self._brief(state, attempt),
                                  **options)
            except Exception as exc:
                # No confirmed worker result. Keep siblings alive and do not grant fallback.
                attempt.update(status="interrupted", error=str(exc) or type(exc).__name__)
                reply = dict(status="interrupted", bot=member, error=attempt["error"])
            else:
                attempt.update(status=reply["status"], worker_run_id=reply["run_id"])
                for key in ("text", "error", "error_kind", "timeout_kind", "progress_path", "log_path",
                            "conversation_id", "last_activity_at", "elapsed_seconds", "idle_seconds"):
                    if key in reply:
                        attempt[key] = reply[key]
            if len(group) > 1:
                save(path, state)
            return reply

        # The run lock spans the batch. Only this event loop writes its checkpoints.
        try:
            async with asyncio.TaskGroup() as pool:
                tasks = [pool.create_task(worker(a)) for a in group]
        finally:
            finalize_group(state)
            save(path, state)
        current = snapshot(state, squad.max_handoffs)
        if len(group) > 1:
            return dict(current, results=group)
        return dict(tasks[0].result(), squad=self.key, squad_run_id=state["run_id"], revision=current["revision"],
                    squad_status=current["status"], remaining_handoffs=current["remaining_handoffs"],
                    **recovery(state))

    async def execute_host(self, ref, member, project, squad, bot):
        with self.locked(ref["run_id"], project) as (path, state):
            if ref["revision"] != revision_of(state) or not state["attempts"]:
                raise ValueError("Stale host assignment")
            attempt = state["attempts"][-1]
            if "batch_size" in attempt or attempt["bot"] != member or member not in squad.members:
                raise ValueError("Host assignment no longer matches its roster")
            if attempt["status"] != "awaiting_host":
                raise ValueError("Host assignment already executed or interrupted; inspect its saved result")
            attempt.pop("handoff")
            return await self._execute_group(path, state, project, squad, {member: bot})

    async def execute_parallel_host(self, ref, project, squad, bots):
        with self.locked(ref["run_id"], project) as (path, state):
            require_revision(state, ref["revision"])
            if ref.get("squad") != self.key or state["status"] != "awaiting_host":
                raise ValueError("No pending parallel handoff for this run")
            group = last_group(state)
            if len(group) < 2 or any(a["bot"] not in squad.members for a in group):
                raise ValueError("Expected a pending batch with the original members")
            if len(group) > snapshot(state, squad.max_handoffs)["remaining_handoffs"]:
                raise ValueError("Insufficient handoffs for the pending batch")
            group[-1].pop("handoff")
            return await self._execute_group(path, state, project, squad, bots)

    def cancel_pending(self, run_id, project, limit, revision, reason):
        with self.locked(run_id, project) as (path, state):
            require_revision(state, revision)
            if state["status"] != "awaiting_host":
                if state["attempts"] and state["attempts"][-1].get("cancel_reason") == reason:
                    return snapshot(state, limit)
                raise ValueError("No pending host assignment to cancel. Check the run status.")
            if not reason.strip():
                raise ValueError("Explain why the host assignment could not execute")
            attempt = state["attempts"][-1]
            attempt.pop("handoff")
            for entry in last_group(state):
                entry.update(status="interrupted", error=reason, cancel_reason=reason)
            state["status"] = "blocked"
            save(path, state)
            return snapshot(state, limit)

    def record_fallback(self, run_id, project, limit, revision, member, result):
        with self.locked(run_id, project) as (path, state):
            attempts = state["attempts"]
            # An identical replay after a lost response must not record a second substitute.
            if (type(revision) is int and attempts and revision == revision_of(state) - 1
                    and attempts[-1]["status"] == "leader_fallback"
                    and attempts[-1]["bot"] == member and attempts[-1]["text"] == result):
                return snapshot(state, limit)
            require_revision(state, revision)
            if "parallel_start" in state:
                failed = unresolved(state).get(member, {})
                eligible = state["status"] == "blocked" and failed.get("fallback_allowed")
            else:
                failed = attempts[-1] if attempts else {}
                eligible = recovery(state)["fallback_allowed"] and failed.get("bot") == member
            if not eligible:
                raise ValueError("Leader substitution requires two consecutive errors for this member and task")
            if not result.strip():
                raise ValueError("Supply the substitute result")
            attempts.append(dict(status="leader_fallback", actor="leader", bot=member,
                                 task=failed["task"], text=result,
                                 recorded_at=datetime.now(timezone.utc).isoformat()))
            settle(state)
            save(path, state)
            return snapshot(state, limit)

    def finish(self, run_id, project, limit, revision, result):
        with self.locked(run_id, project) as (path, state):
            require_revision(state, revision)
            if state.get("versions") or state.get("review_required"):
                raise ValueError("Review workflows use submit_review and per-channel results instead of finish")
            if state["status"] == "completed":
                if state.get("result") != result:
                    raise ValueError("Run already completed with a different result. Check the run status.")
                return snapshot(state, limit)
            if ("parallel_start" in state or not state["attempts"] or state["attempts"][-1]["status"] not in ("completed", "leader_fallback")
                    or not result.strip()):
                raise ValueError("Complete the assignment or record an eligible fallback before finishing")
            state.update(status="completed", result=result)
            state.pop("error", None)
            save(path, state)
            return snapshot(state, limit)
