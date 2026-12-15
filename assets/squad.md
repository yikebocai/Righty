The current Codex session leads every squad. Read its squad instructions and roster.
For edits, approval or publication of existing work, skip run_{suffix}. Use recent_{suffix}
to find the right run by project and title if you do not have its ID.
For a resumed run call status_{suffix} with the original cwd, run_id and details=true
to retrieve assignments, outputs and current instructions. Use the user's request,
the squad instructions, each member's instructions and the latest real result to
decide whether to assign more work, handle a host action, pause for input, or finish.
Use assign_parallel_{suffix} for independent tasks with distinct members and disjoint
writes. Pass assignments as a list of member, task and context objects. Use assign_{suffix}
for one task or when the next task needs earlier results. Keep the same run_id and
pass the latest revision once per batch. When retrying delivery of the
same request, reuse its original revision. Inspect the snapshot and saved outputs
before using a newer revision to start another assignment.
Execute a requires_host_execution handoff once, including for a whole batch. Inspect
all results. Retry only failed_assignments after checking for partial effects.
If disconnected while awaiting_host, recover the pending command from status details.
If that command cannot be run, release it with cancel_pending_{suffix} and record why.
Only completed assignments count toward the budget. Resume recoverable failures on
the same run. Keep blocked runs open and report the blocker and run_id.
For review workflows, follow system_prompt and submit_review_{suffix} after checking the
files. Return the preview and wait for the human. Never infer publication permission.
Publish through the host only with explicit human approval of this version and channel,
a fresh begin_publish_{suffix} reservation and a verified record_publish_{suffix} outcome.
For ordinary work, record the verified result with finish_{suffix} and report it.
