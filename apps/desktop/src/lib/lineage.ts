import type { ThreadSummary } from "./types";

// A sub-agent works in a thread of its own, that hangs from the thread that started it: the
// user only talks to the one at the top. Sub-agents may have their own, at any depth.

/** The thread that started the sub-agent `id`; `undefined` for a thread of the user's. */
export function parentOf(threads: ThreadSummary[], id: string | null): ThreadSummary | undefined {
  const parentId = threads.find((t) => t.id === id)?.parent?.threadId;
  return parentId === undefined ? undefined : threads.find((t) => t.id === parentId);
}

/** The user's thread at the top of the family of `id`: itself, unless it is a sub-agent. */
export function rootOf(threads: ThreadSummary[], id: string | null): ThreadSummary | undefined {
  let root = threads.find((t) => t.id === id);
  for (let above = root; above; above = parentOf(threads, above.id)) root = above;
  return root;
}

/** A thread and all the sub-agents under it. */
export function familyOf(threads: ThreadSummary[], id: string): Set<string> {
  const family = new Set([id]);
  // A set gives the members added while it is walked: the sub-agents of sub-agents too.
  for (const member of family) {
    for (const thread of threads) if (thread.parent?.threadId === member) family.add(thread.id);
  }
  return family;
}

/** The threads that wait for the user, and all those above them: the way to the decision. */
export function needingUser(threads: ThreadSummary[]): Set<string> {
  const needing = new Set<string>();
  for (const thread of threads) {
    if (!thread.waiting) continue;
    for (let at: ThreadSummary | undefined = thread; at && !needing.has(at.id); at = parentOf(threads, at.id)) {
      needing.add(at.id);
    }
  }
  return needing;
}

/**
 * How to name a sub-agent that has done nothing yet: small computers run them one after the
 * other, and those left when the parent stops never start. `null` for all other threads.
 */
export function idleKey(threads: ThreadSummary[], thread: ThreadSummary): "agents.queued" | "agents.notStarted" | null {
  if (!thread.parent || thread.status !== "idle") return null;
  return parentOf(threads, thread.id)?.status === "working" ? "agents.queued" : "agents.notStarted";
}
