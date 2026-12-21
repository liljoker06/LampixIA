import { create } from "zustand";
import { needingUser } from "./lineage";
import type { Project, ThreadSummary } from "./types";

/** Hours a thread stays on the map once its answer is over. */
export const RECENT_HOURS = 24;
/** The user's threads at rest shown at most, all projects together. */
const MAX_RESTING = 12;

export interface Agent {
  thread: ThreadSummary;
  /** It waits for the user, or a sub-agent under it does. */
  needsUser: boolean;
  /** Its sub-agents, in the order they were started. */
  subAgents: Agent[];
}

/**
 * The agents of the map: the user's threads where a model works, and those that stopped lately,
 * each with its sub-agents. Those that need the user come first, then those at work, then the latest.
 */
export function agentsOf(threads: ThreadSummary[], now: number): Agent[] {
  const needing = needingUser(threads);
  const since = now - RECENT_HOURS * 60 * 60 * 1000;
  const started = new Map<string, ThreadSummary[]>();
  for (const thread of threads) {
    if (!thread.parent) continue;
    const siblings = started.get(thread.parent.threadId);
    if (siblings) siblings.push(thread);
    else started.set(thread.parent.threadId, [thread]);
  }
  const agent = (thread: ThreadSummary): Agent => ({
    thread,
    needsUser: needing.has(thread.id),
    subAgents: latestTeam(started.get(thread.id) ?? [])
      .filter((sub) => sub.status === "working" || sub.updatedAt >= since)
      .map(agent),
  });

  const rank = (thread: ThreadSummary) => (needing.has(thread.id) ? 0 : thread.status === "working" ? 1 : 2);
  const own = threads.filter((thread) => !thread.parent);
  const working = own.filter((thread) => thread.status === "working");
  const resting = own
    .filter((thread) => thread.status !== "working" && thread.status !== "idle" && thread.updatedAt >= since)
    .sort((a, b) => b.updatedAt - a.updatedAt)
    .slice(0, MAX_RESTING);
  return [...working, ...resting].sort((a, b) => rank(a) - rank(b) || b.updatedAt - a.updatedAt).map(agent);
}

/** The sub-agents of the last answer that started some: the earlier ones stay with their answer. */
function latestTeam(subAgents: ThreadSummary[]): ThreadSummary[] {
  // The id settles a tie: the list itself is sorted by activity, and would keep changing the order.
  const team = subAgents.sort((a, b) => a.createdAt - b.createdAt || a.id.localeCompare(b.id));
  const answer = team.at(-1)?.parent?.messageId;
  return team.filter((sub) => sub.parent?.messageId === answer);
}

/** Every thread on the map, sub-agents included. */
export const threadsOf = (agents: Agent[]): ThreadSummary[] =>
  agents.flatMap((agent) => [agent.thread, ...threadsOf(agent.subAgents)]);

export interface Branch {
  /** `undefined`: the threads without a project. */
  project: Project | undefined;
  agents: Agent[];
}

/** The agents under their project, in the order of each project's first agent. */
export function branchesOf(agents: Agent[], projects: Project[]): Branch[] {
  const byProject = new Map<string | undefined, Branch>();
  for (const agent of agents) {
    const project = projects.find((p) => p.id === agent.thread.projectId);
    const branch = byProject.get(project?.id) ?? { project, agents: [] };
    branch.agents.push(agent);
    byProject.set(project?.id, branch);
  }
  return [...byProject.values()];
}

interface AgentsState {
  /** What the right panel shows, kept until the app closes. */
  tab: "thread" | "agents";
  /** The agent whose details are open on the map. */
  open: string | null;
  setTab(tab: "thread" | "agents"): void;
  toggle(threadId: string): void;
}

export const useAgents = create<AgentsState>()((set, get) => ({
  tab: "thread",
  open: null,

  setTab(tab) {
    set({ tab });
  },

  toggle(threadId) {
    set({ open: get().open === threadId ? null : threadId });
  },
}));
